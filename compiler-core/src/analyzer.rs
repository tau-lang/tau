//! Performs basic semantic analysis and type checking

use crate::{
    ast::{
        ResolvedAst, TypedAst, TypedExpr, UntypedExpr, declaration::DeclFolder,
        expression::ExprFolder, fold_vec,
    },
    context::Context,
    error::{Error, Result, diagnostic, label},
    type_::{Typed, environment::Environment, unify},
};

pub struct SemanticAnalyzer<'a, 'ctx> {
    pub(crate) context: &'ctx mut Context,
    pub(crate) environment: &'a mut Environment,
}

impl<'a, 'ctx> SemanticAnalyzer<'a, 'ctx> {
    /// Creates a new analyzer from the given environment. This environment is
    /// normally created by the header.
    pub fn new(context: &'ctx mut Context, environment: &'a mut Environment) -> Self {
        Self {
            context,
            environment,
        }
    }

    /// Fold an untyped ast to a typed ast.
    pub fn fold_ast(&mut self, ast: ResolvedAst) -> Result<TypedAst> {
        fold_vec(ast, |decl| self.fold_decl(decl))
    }

    /// Infers the type to the given expression.
    pub fn infer(&mut self, expr: UntypedExpr) -> Result<TypedExpr> {
        self.fold_expr(expr)
    }

    /// Infers the type of the given expression and tries to unify it with the
    /// given type, recording any unification error that might take place.
    pub(crate) fn infer_and_unify(
        &mut self,
        expression: UntypedExpr,
        expected: &Typed,
    ) -> Result<TypedExpr> {
        let expression = self.infer(expression)?;
        unify(expression.type_(), expected).map_err(|d| {
            Error::new(diagnostic(d, &expression).with_label(label(
                format!("expression has type {}", expression.type_()),
                &expression,
            )))
        })?;
        Ok(expression)
    }

    pub(crate) fn not_unified(message: String, expression: &TypedExpr) -> Error {
        Error::new(diagnostic(message, expression).with_label(label(
            format!("expression has type {}", expression.type_()),
            expression,
        )))
    }

    pub(crate) fn new_unbound_var(&mut self) -> Typed {
        self.environment.new_unbound_var()
    }
}
