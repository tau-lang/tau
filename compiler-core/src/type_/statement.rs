use crate::{
    analyzer::SemanticAnalyzer,
    ast::{
        TypedStmt,
        ast_type::AstTypeDecl,
        expression::{Expr, TypedExprVisitor},
        fold_vec,
        identifier::Identifier,
        prelude::*,
        statement::{Stmt, StmtFolder, StmtVisitor},
    },
    error::{Error, Result, diagnostic, label},
    lexer::Source,
    type_::{Typed, Untyped, prelude::*, unify},
};

impl<'a, 'ctx> StmtFolder for SemanticAnalyzer<'a, 'ctx> {
    type Type = Untyped;
    type Output = Result<TypedStmt>;

    fn fold_block(&mut self, statements: Vec<Stmt<Self::Type>>, source: Source) -> Self::Output {
        let statements = fold_vec(statements, |stmt| self.fold_stmt(stmt))?;
        Ok(block(statements, source))
    }

    fn fold_let(
        &mut self,
        name: Identifier,
        declared: Option<AstTypeDecl<Self::Type>>,
        initializer: Expr<Self::Type>,
        source: Source,
        _: Self::Type,
    ) -> Self::Output {
        let initializer = self.infer(initializer)?;
        let type_ = initializer.type_().clone();
        let declared = if let Some(declared) = declared {
            let declared = self.fold_ast_type(declared)?;
            let expected = declared.resolved();
            unify(&type_, expected).map_err(|d| {
                Error::new(
                    diagnostic(d, source)
                        .with_label(label(
                            format!("declared type was {}", declared.resolved()),
                            &name,
                        ))
                        .with_label(label(
                            format!("initializer has type {}", type_),
                            &initializer,
                        )),
                )
            })?;
            Some(declared)
        } else {
            None
        };
        self.environment.declare_var(name.clone(), type_.clone())?;
        Ok(let_(name, declared, initializer, source, type_))
    }

    fn fold_return(&mut self, value: Option<Expr<Self::Type>>, source: Source) -> Self::Output {
        let value = if let Some(value) = value {
            let value = self.infer(value)?;
            unify(value.type_(), self.environment.return_type())
                .map_err(|m| SemanticAnalyzer::not_unified(m, &value))?;
            Some(value)
            // Some(self.infer_and_unify(value,
            // self.environment.return_type())?)
        } else {
            None
        };
        Ok(return_(value, source))
    }

    fn fold_break(&mut self, source: Source) -> Self::Output {
        Ok(break_(source))
    }

    fn fold_if(
        &mut self,
        condition: Expr<Self::Type>,
        if_branch: Vec<Stmt<Self::Type>>,
        else_branch: Option<Vec<Stmt<Self::Type>>>,
        source: Source,
    ) -> Self::Output {
        let condition = self.infer_and_unify(condition, &bool())?;
        let if_branch = fold_vec(if_branch, |stmt| self.fold_stmt(stmt))?;
        let else_branch = if let Some(else_branch) = else_branch {
            Some(fold_vec(else_branch, |stmt| self.fold_stmt(stmt))?)
        } else {
            None
        };
        Ok(if_(condition, if_branch, else_branch, source))
    }

    fn fold_while(
        &mut self,
        condition: Expr<Self::Type>,
        body: Vec<Stmt<Self::Type>>,
        source: Source,
    ) -> Self::Output {
        let condition = self.infer_and_unify(condition, &bool())?;
        let body = fold_vec(body, |stmt| self.fold_stmt(stmt))?;
        Ok(while_(condition, body, source))
    }

    fn fold_expr_stmt(&mut self, expr: Expr<Self::Type>, source: Source) -> Self::Output {
        let expr = self.infer(expr)?;
        Ok(expr_stmt(expr, source))
    }
}

impl<'a, 'b, 'ctx> StmtVisitor<'a> for SemanticAnalyzer<'b, 'ctx> {
    type Type = Typed;
    type Output = Result<()>;

    fn visit_block(&mut self, statements: &'a [Stmt<Self::Type>]) -> Self::Output {
        for statement in statements {
            self.visit_stmt(statement)?;
        }
        Ok(())
    }

    fn visit_let(
        &mut self,
        _: &'a Identifier,
        _: &'a Option<AstTypeDecl<Self::Type>>,
        initializer: &'a Expr<Self::Type>,
        _: &'a Self::Type,
    ) -> Self::Output {
        self.visit_expr(initializer)
    }

    fn visit_return(&mut self, value: &'a Option<Expr<Self::Type>>) -> Self::Output {
        match value {
            Some(value) => self.visit_expr(value),
            None => Ok(()),
        }
    }

    fn visit_break(&mut self) -> Self::Output {
        Ok(())
    }

    fn visit_if(
        &mut self,
        condition: &'a Expr<Self::Type>,
        if_branch: &'a [Stmt<Self::Type>],
        else_branch: &'a Option<Vec<Stmt<Self::Type>>>,
    ) -> Self::Output {
        self.visit_expr(condition)?;
        for stmt in if_branch {
            self.visit_stmt(stmt)?;
        }
        if let Some(else_branch) = else_branch {
            for stmt in else_branch {
                self.visit_stmt(stmt)?;
            }
        }
        Ok(())
    }

    fn visit_while(
        &mut self,
        condition: &'a Expr<Self::Type>,
        body: &'a [Stmt<Self::Type>],
    ) -> Self::Output {
        self.visit_expr(condition)?;
        for stmt in body {
            self.visit_stmt(stmt)?;
        }
        Ok(())
    }

    fn visit_expr_stmt(&mut self, expr: &'a Expr<Self::Type>) -> Self::Output {
        self.visit_expr(expr)
    }
}
