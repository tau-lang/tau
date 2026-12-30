use crate::{
    analyzer::SemanticAnalyzer,
    ast::{
        Identifier, TypedDecl, Unfold,
        ast_type::AstTypeDecl,
        declaration::{DeclFolder, FuncDecl, StructDecl},
        expression::Expr,
        fold_vec,
        path::Path,
        prelude::*,
        statement::{StmtFolder, StmtVisitor},
    },
    error::Result,
    lexer::Source,
    type_::{Typed, Untyped},
};
use std::collections::HashMap;

impl<'a, 'ctx> SemanticAnalyzer<'a, 'ctx> {
    pub(crate) fn fold_ast_type(
        &self,
        ast_type: AstTypeDecl<Untyped>,
    ) -> Result<AstTypeDecl<Typed>> {
        let resolved = self.environment.find_type(ast_type.declared())?;
        let (declared, _, source) = ast_type.unfold();
        Ok(AstTypeDecl::new(declared, resolved, source))
    }
}

impl<'a, 'ctx> DeclFolder for SemanticAnalyzer<'a, 'ctx> {
    type DeclType = Typed;
    type ExprType = Untyped;
    type Output = Result<TypedDecl>;

    fn fold_import(&mut self, path: Path, source: Source) -> Self::Output {
        Ok(import(path, source))
    }

    fn fold_module(&mut self, name: Identifier, source: Source) -> Self::Output {
        Ok(module(name, source))
    }

    fn fold_struct(&mut self, s: StructDecl<Self::DeclType>, source: Source) -> Self::Output {
        let (name, fields) = s.unfold();
        Ok(struct_(StructDecl::new(name, fields), source))
    }

    fn fold_function(
        &mut self,
        function: FuncDecl<Self::DeclType, Self::ExprType>,
        source: Source,
    ) -> Self::Output {
        let (name, return_type, params, body, modifiers) = function.unfold();

        self.environment.begin_scope(HashMap::new());
        for (name, type_) in &params {
            self.environment
                .declare_var(name.clone(), type_.resolved().clone())?
        }
        self.environment
            .set_return_type(return_type.resolved().clone());
        let body = fold_vec(body, |stmt| self.fold_stmt(stmt))?;
        for stmt in &body {
            self.visit_stmt(stmt)?;
        }
        self.environment.end_scope();
        Ok(func(
            FuncDecl::new(name, return_type, params, body, modifiers),
            source,
        ))
    }

    fn fold_const(
        &mut self,
        name: Identifier,
        type_: AstTypeDecl<Self::DeclType>,
        initializer: Expr<Self::ExprType>,
        source: Source,
    ) -> Self::Output {
        let initializer = self.infer_and_unify(initializer, type_.resolved())?;
        Ok(const_(name, type_, initializer, source))
    }
}
