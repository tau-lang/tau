use crate::LlvmCodeGen;
use inkwell::types::{BasicMetadataTypeEnum, BasicType, BasicTypeEnum};
use std::sync::Arc;
use tau_core::{
    ast::{
        Identifier,
        ast_type::AstTypeDecl,
        declaration::{DeclFolder, DeclVisitor, FuncDecl, StructDecl},
        expression::{Expr, ExprFolder},
        fold_vec,
        path::Path,
        statement::StmtFolder,
    },
    error::DynResult,
    lexer::Source,
    type_::Typed,
};

impl<'a, 'b, 'ctx> DeclVisitor<'a> for LlvmCodeGen<'b, 'ctx> {
    type DeclType = Typed;
    type ExprType = Typed;
    type Output = DynResult<()>;

    fn visit_import(&mut self, path: &'a Path, _: Source) -> Self::Output {
        let symbol = path.name().symbol();
        let module = self.tau_ctx.find_module(&symbol).expect("module exists");

        let ptr = module.ast().lock().unwrap();
        if let Some(ast) = &*ptr {
            for decl in ast {
                self.visit_decl(decl)?;
            }
        } else {
            eprintln!("Module does not exists. This may be a hard error in the future.");
        };
        Ok(())
    }

    fn visit_module(&mut self, _: &Identifier, _: Source) -> Self::Output {
        Ok(())
    }

    fn visit_struct(&mut self, struct_: &'a StructDecl<Self::DeclType>, _: Source) -> Self::Output {
        let name = struct_.name.symbol();

        self.context.opaque_struct_type(name.as_str());

        let indices = struct_
            .fields
            .iter()
            .enumerate()
            .map(|(index, (name, _))| (name.symbol(), index as u32))
            .collect();
        self.structs.insert(name, Arc::new(indices));

        Ok(())
    }

    fn visit_function(
        &mut self,
        function: &'a FuncDecl<Self::DeclType, Self::ExprType>,
        _: Source,
    ) -> Self::Output {
        let name = function.name.symbol().as_str();
        // Check if a function was already declared. This may be the case
        // because:
        // - The same function gets imported multiple times directly and/or
        //   indirectly.
        // - The same extern function is declared in different modules.
        // We need to return in these two cases. Furthermore, we expect that
        // functions in different modules always have different names because of
        // name mangling. Additionally, we also expect that if a function was
        // declared mutliple times with the same name, then this error was
        // reported inside the semantic analyser. Passing an ast that violates
        // these expections is undefined behaviour.
        if self.module.get_function(name).is_some() {
            return Ok(());
        }
        let arguments = function
            .params
            .iter()
            .map(|(_, type_)| self.fold_type(type_.resolved()).into())
            .collect::<Vec<BasicMetadataTypeEnum>>();
        // Tau does not yet support var args.
        let is_var_args = false;
        let fn_type = if function.return_type.resolved().is_void() {
            self.context.void_type().fn_type(&arguments, is_var_args)
        } else {
            let return_type = self.fold_type(function.return_type.resolved());
            return_type.fn_type(&arguments, is_var_args)
        };
        let fn_value = self.module.add_function(name, fn_type, None);

        // set argument names
        for (arg, (name, _)) in fn_value.get_param_iter().zip(&function.params) {
            arg.set_name(name.symbol().as_str());
        }

        Ok(())
    }

    fn visit_const(
        &mut self,
        _name: &'a Identifier,
        _type_: &'a AstTypeDecl<Self::DeclType>,
        _initializer: &'a Expr<Self::ExprType>,
        _: Source,
    ) -> Self::Output {
        Ok(())
    }
}

impl<'a, 'ctx> DeclFolder for LlvmCodeGen<'a, 'ctx> {
    type DeclType = Typed;
    type ExprType = Typed;
    type Output = DynResult<()>;

    fn fold_import(&mut self, _: Path, _: Source) -> Self::Output {
        Ok(())
    }

    fn fold_module(&mut self, name: Identifier, _: Source) -> Self::Output {
        let module = self
            .tau_ctx
            .find_module(&name.symbol())
            .expect("module exists");

        let ptr = match module.ast().lock() {
            Ok(mut guard) => guard.take(),
            Err(_) => unreachable!(),
        };
        let ast = match ptr {
            Some(ast) => ast,
            // Module was already linked, skip.
            // This may become a hard error in the future.
            None => return Ok(()),
        };

        let module = self.context.create_module(name.as_str());
        module.set_name(name.as_str());
        let mut emitter = LlvmCodeGen::new(self.tau_ctx, self.context, &module);
        emitter.fold_ast(ast)?;
        self.structs.extend(emitter.structs);
        Ok(self.module.link_in_module(module)?)
    }

    fn fold_struct(&mut self, struct_: StructDecl<Self::DeclType>, _: Source) -> Self::Output {
        let name = struct_.name.symbol();

        let fields = struct_
            .fields
            .iter()
            .map(|(_, type_)| self.fold_type(type_.resolved()))
            .collect::<Vec<BasicTypeEnum>>();

        let struct_type = self
            .context
            .get_struct_type(name.as_str())
            .expect("opaque type exists");
        struct_type.set_body(&fields, false);
        Ok(())
    }

    fn fold_function(
        &mut self,
        func: FuncDecl<Self::DeclType, Self::ExprType>,
        _: Source,
    ) -> Self::Output {
        if func.modifiers.is_extern {
            return Ok(());
        }

        let function = self
            .get_function(func.name.name())
            .expect("prototype exists");
        let entry = self.context.append_basic_block(function, "entry");
        self.builder.position_at_end(entry);
        self.fn_value = Some(function);

        for (arg, (name, type_)) in function.get_param_iter().zip(func.params) {
            let alloca = self.build_entry_block_alloca(name.symbol().as_str(), type_.resolved());
            self.builder.build_store(alloca, arg)?;
            self.variables.insert(name.symbol(), alloca);
        }

        self.begin_scope();
        fold_vec(func.body, |statement| self.fold_stmt(statement))?;
        // Return in void functions is implicit
        if !self.has_returned() && func.return_type.resolved().is_void() {
            self.builder.build_return(None)?;
        }
        self.end_scope();

        if function.verify(true) {
            Ok(())
        } else {
            function.print_to_stderr();
            unsafe {
                function.delete();
            }

            Err("Invalid generated function.".into())
        }
    }

    fn fold_const(
        &mut self,
        _name: Identifier,
        type_: AstTypeDecl<Self::DeclType>,
        initializer: Expr<Self::ExprType>,
        _: Source,
    ) -> Self::Output {
        let _type_ = self.fold_type(type_.resolved());
        let _initializer = self.fold_expr(initializer)?;
        todo!()
    }
}
