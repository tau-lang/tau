use crate::{
    analyzer::SemanticAnalyzer,
    ast::{
        Identifier, Location, TypedExpr,
        expression::{Expr, ExprFolder, TypedExprVisitor},
        fold_vec,
        origin::{BinaryOp, Literal, Origin, UnaryOp},
        path::Path,
        prelude::*,
    },
    error::{Error, Result, diagnostic, error, label, primary},
    lexer::Source,
    type_::{
        Type, Typed, Untyped,
        environment::{Item, Namespace},
        prelude::*,
        unify, with_collapsed_links,
    },
};
use codespan_reporting::diagnostic::Diagnostic;
use std::ops::Deref;

impl<'a, 'ctx> ExprFolder for SemanticAnalyzer<'a, 'ctx> {
    type Type = Untyped;
    type Output = Result<TypedExpr>;

    fn fold_unary(
        &mut self,
        operator: Origin<UnaryOp>,
        right: Expr<Self::Type>,
        _: Self::Type,
    ) -> Self::Output {
        let right = self.fold_expr(right)?;
        match operator.kind() {
            UnaryOp::Neg => {
                let type_ = right.type_().clone();
                Ok(unary(operator, right, type_))
            }
            UnaryOp::Not => {
                unify(right.type_(), &bool())
                    .map_err(|d| Error::new(diagnostic(d, operator.merge(&right))))?;
                Ok(unary(operator, right, bool()))
            }
            UnaryOp::Ref => {
                let type_ = ptr(right.type_().clone(), true);
                Ok(unary(operator, right, type_))
            }
            UnaryOp::Deref => {
                // Type must be known here
                let inner_type =
                    with_collapsed_links(right.type_(), |type_| match type_.as_ref() {
                        Type::Ptr { type_, .. } => Ok(type_.clone()),
                        _ => error(
                            diagnostic(
                                format!("expected pointer, got {}", right.type_()),
                                operator.merge(&right),
                            )
                            .with_label(label(format!("right has type {}", right.type_()), &right)),
                        ),
                    })?;
                Ok(unary(operator, right, inner_type))
            }
        }
    }

    fn fold_binary(
        &mut self,
        left: Expr<Self::Type>,
        operator: Origin<BinaryOp>,
        right: Expr<Self::Type>,
        _: Self::Type,
    ) -> Self::Output {
        Ok(match operator.kind() {
            // (a -> a) -> a
            BinaryOp::Set => {
                let left = self.infer(left)?;
                let right = self.infer(right)?;
                unify(left.type_(), right.type_()).map_err(|d| {
                    Error::new(
                        diagnostic(d, left.merge(&right))
                            .with_label(label(
                                format!("left side has type {}", left.type_()),
                                &left,
                            ))
                            .with_label(label(
                                format!("right side has type {}", right.type_()),
                                &right,
                            )),
                    )
                })?;
                let type_ = left.type_().clone();
                binary(left, operator, right, type_)
            }

            // (number -> number) -> number
            BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Mod
            | BinaryOp::SetAdd
            | BinaryOp::SetSub
            | BinaryOp::SetMul
            | BinaryOp::SetDiv => {
                let left = self.infer(left)?;
                let right = self.infer(right)?;
                unify(left.type_(), right.type_()).map_err(|d| {
                    Error::new(
                        diagnostic(d, left.merge(&right))
                            .with_label(label(
                                format!("left side has type {}", left.type_()),
                                &left,
                            ))
                            .with_label(label(
                                format!("right side has type {}", right.type_()),
                                &right,
                            )),
                    )
                })?;
                let type_ = left.type_().clone();
                binary(left, operator, right, type_)
            }

            // (a -> a) -> bool
            BinaryOp::Eq | BinaryOp::Neq => {
                let left = self.infer(left)?;
                let right = self.infer(right)?;
                unify(left.type_(), right.type_()).map_err(|d| {
                    Error::new(
                        diagnostic(d, left.merge(&right))
                            .with_label(label(
                                format!("left side has type {}", left.type_()),
                                &left,
                            ))
                            .with_label(label(
                                format!("right side has type {}", right.type_()),
                                &right,
                            )),
                    )
                })?;
                binary(left, operator, right, bool())
            }

            // (number -> number) -> bool
            BinaryOp::Low | BinaryOp::Leq | BinaryOp::Gre | BinaryOp::Geq => {
                let left = self.infer(left)?;
                let right = self.infer(right)?;
                unify(left.type_(), right.type_()).map_err(|d| {
                    Error::new(
                        diagnostic(d, left.merge(&right))
                            .with_label(label(
                                format!("left side has type {}", left.type_()),
                                &left,
                            ))
                            .with_label(label(
                                format!("right side has type {}", right.type_()),
                                &right,
                            )),
                    )
                })?;
                binary(left, operator, right, bool())
            }

            // (bool -> bool) -> bool
            BinaryOp::And | BinaryOp::Or => {
                let left = self.infer(left)?;
                let right = self.infer(right)?;
                unify(left.type_(), &bool()).map_err(|d| {
                    Error::new(
                        diagnostic(d, left.merge(&right)).with_label(label(
                            format!("left side has type {}", left.type_()),
                            &left,
                        )),
                    )
                })?;
                unify(right.type_(), &bool()).map_err(|d| {
                    Error::new(diagnostic(d, left.merge(&right)).with_label(label(
                        format!("right side has type {}", right.type_()),
                        &right,
                    )))
                })?;
                binary(left, operator, right, bool())
            }
        })
    }

    fn fold_access_struct(
        &mut self,
        left: Expr<Self::Type>,
        right: Identifier,
        _: Self::Type,
    ) -> Self::Output {
        let left = self.fold_expr(left)?;
        let name = with_collapsed_links(left.type_(), |object| match object.as_ref() {
            Type::Named { name, .. } => Ok(*name),
            _ => error(
                diagnostic(
                    "associatens can only be used on named types",
                    left.merge(&right),
                )
                .with_label(label(format!("object has type {}", left.type_()), &left)),
            ),
        })?;
        let struct_ = self
            .context
            .find_struct(&name)
            .unwrap_or_else(|| panic!("expected struct {} exists", name));
        let type_ = struct_.find_item(&right)?.type_().clone();
        Ok(access_struct(left, right, type_))
    }

    fn fold_index_array(
        &mut self,
        object: Expr<Self::Type>,
        index: Expr<Self::Type>,
        source: Source,
        _: Self::Type,
    ) -> Self::Output {
        let object = self.infer(object)?;
        let index = self.infer_and_unify(index, &usize())?;
        let type_ = with_collapsed_links(object.type_(), |type_| match type_.deref() {
            Type::Array { type_, .. } => Ok(type_.clone()),
            _ => error(diagnostic("not an array", source)),
        })?;
        Ok(index_array(object, index, source, type_))
    }

    fn fold_call(
        &mut self,
        path: Path,
        arguments: Vec<Expr<Self::Type>>,
        source: Source,
        _: Self::Type,
    ) -> Self::Output {
        let arguments = fold_vec(arguments, |expr| self.infer(expr))?;

        let type_def = self.environment.find_item(&path)?;

        if let Type::Fn {
            arguments: expected,
            return_,
        } = type_def.type_().as_ref()
        {
            if arguments.len() != expected.len() {
                return error(diagnostic("argument len differs", &path));
            }
            for (i, (t1, t2)) in arguments.iter().zip(expected).enumerate() {
                unify(t1.type_(), t2).map_err(|d| {
                    Error::new(
                        diagnostic(d, source)
                            .with_label(label(
                                format!("parameter {} expected type {}", i, t2),
                                &path,
                            ))
                            .with_label(label(format!("but got {} instead", t1.type_()), t1)),
                    )
                })?;
            }
            Ok(call(
                path.mangle(type_def.mangled()),
                arguments,
                source,
                return_.clone(),
            ))
        } else {
            error(diagnostic("callee is not a function", &path))
        }
    }

    fn fold_create_array(
        &mut self,
        mut fields: Vec<Expr<Self::Type>>,
        source: Source,
        _: Self::Type,
    ) -> Self::Output {
        let (fields, type_) = {
            let size = fields.len();
            let mut typed_fields = Vec::with_capacity(size);
            let tail = fields.split_off(1);
            let head = fields.pop().unwrap();
            let head = self.infer(head)?;
            // All elements in an array must have the same type as the first
            // element.
            let expected = head.type_().clone();
            typed_fields.push(head);
            for field in tail {
                let field = self.infer(field)?;
                unify(field.type_(), &expected)
                    .map_err(|m| SemanticAnalyzer::not_unified(m, &field))?;
                typed_fields.push(field)
            }
            (typed_fields, array(expected, size as u32))
        };
        Ok(create_array(fields, source, type_))
    }

    fn fold_create_struct(
        &mut self,
        path: Path,
        fields: Vec<(Identifier, Expr<Self::Type>)>,
        source: Source,
        _: Self::Type,
    ) -> Self::Output {
        let mut folded = Vec::with_capacity(fields.len());
        let type_def = self.environment.find_item(&path)?;
        let mangled = type_def.mangled();
        let type_ = type_def.type_().clone();
        let struct_interface = self
            .context
            .find_struct(&mangled)
            .unwrap_or_else(|| panic!("expected struct {} exists", mangled))
            .clone();
        for (name, expr) in fields {
            let item = struct_interface.find_item(&name)?;
            let expected = item.type_();
            let expr = self.infer_and_unify(expr, expected)?;
            unify(expr.type_(), expected).map_err(|m| SemanticAnalyzer::not_unified(m, &expr))?;
            folded.push((name, expr));
        }
        Ok(create_struct(path.mangle(mangled), folded, source, type_))
    }

    fn fold_ternary(
        &mut self,
        condition: Expr<Self::Type>,
        if_branch: Expr<Self::Type>,
        else_branch: Expr<Self::Type>,
        source: Source,
        _: Self::Type,
    ) -> Self::Output {
        // Check the condition
        let condition = self.fold_expr(condition)?;

        // Fold both branches
        let if_branch = self.fold_expr(if_branch)?;
        let else_branch = self.fold_expr(else_branch)?;

        // Check if the return type of both branches match
        let if_type = if_branch.type_();
        let else_type = else_branch.type_();
        unify(else_type, if_type).map_err(|d| {
            Error::new(
                diagnostic(d, source)
                    .with_label(label(format!("if branch has type {}", if_type), &if_branch))
                    .with_label(label(
                        format!("else branch has type {}", else_type),
                        &else_branch,
                    )),
            )
        })?;
        let type_ = if_type.clone();
        Ok(ternary(condition, if_branch, else_branch, source, type_))
    }

    fn fold_literal(&mut self, value: Origin<Literal>, _: Self::Type) -> Self::Output {
        let type_ = match value.kind() {
            Literal::Int(_) => self.new_unbound_var(),
            Literal::Float(_) => self.new_unbound_var(),
            Literal::Bool(_) => bool(),
            Literal::String(_) => str(),
        };
        Ok(literal(value, type_))
    }

    fn fold_variable(&mut self, path: Path, _: Self::Type) -> Self::Output {
        let origin = self.environment.find_var(&path)?;
        Ok(variable(path, link(origin.type_().clone())))
    }
}

impl<'a, 'b, 'ctx> TypedExprVisitor<'a> for SemanticAnalyzer<'b, 'ctx> {
    type Type = Typed;
    type Output = Result<()>;

    fn visit_unary(
        &mut self,
        operator: &'a Origin<UnaryOp>,
        right: &'a Expr<Self::Type>,
        _: &'a Self::Type,
    ) -> Self::Output {
        self.visit_expr(right)?;
        match operator.kind() {
            UnaryOp::Neg => {
                if !right.type_().is_number() {
                    return error(
                        diagnostic(
                            format!("expected number, got {}", right.type_()),
                            operator.merge(right),
                        )
                        .with_label(label(format!("right has type {}", right.type_()), right)),
                    );
                }
            }
            UnaryOp::Not => {}
            UnaryOp::Ref => {}
            UnaryOp::Deref => {}
        }
        Ok(())
    }

    fn visit_binary(
        &mut self,
        left: &'a Expr<Self::Type>,
        operator: &'a Origin<BinaryOp>,
        right: &'a Expr<Self::Type>,
        _: &'a Self::Type,
    ) -> Self::Output {
        self.visit_expr(left)?;
        self.visit_expr(right)?;

        match operator.kind() {
            // (a -> a) -> a
            BinaryOp::Set => {}

            // (number -> number) -> number
            BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Mod
            | BinaryOp::SetAdd
            | BinaryOp::SetSub
            | BinaryOp::SetMul
            | BinaryOp::SetDiv => {
                if !left.type_().is_number() || !right.type_().is_number() {
                    return error(
                        diagnostic("left and right side must be numbers", left.merge(right))
                            .with_label(label(format!("left side has type {}", left.type_()), left))
                            .with_label(label(
                                format!("right side has type {}", right.type_()),
                                right,
                            )),
                    );
                }
            }

            // (a -> a) -> bool
            BinaryOp::Eq | BinaryOp::Neq => {}

            // (number -> number) -> bool
            BinaryOp::Low | BinaryOp::Leq | BinaryOp::Gre | BinaryOp::Geq => {
                if !left.type_().is_number() || !right.type_().is_number() {
                    return error(
                        diagnostic("left and right side must be numbers", left.merge(right))
                            .with_label(label(format!("left side has type {}", left.type_()), left))
                            .with_label(label(
                                format!("right side has type {}", right.type_()),
                                right,
                            )),
                    );
                }
            }

            // (bool -> bool) -> bool
            BinaryOp::And | BinaryOp::Or => {}
        }
        Ok(())
    }

    fn visit_access_struct(
        &mut self,
        left: &'a Expr<Self::Type>,
        _: &'a Identifier,
        _: &'a Self::Type,
    ) -> Self::Output {
        self.visit_expr(left)
    }

    fn visit_index_array(
        &mut self,
        object: &'a Expr<Self::Type>,
        index: &'a Expr<Self::Type>,
        source: &'a Source,
        _: &'a Self::Type,
    ) -> Self::Output {
        self.visit_expr(object)?;
        if !index.type_().is_int() {
            return error(
                diagnostic("index is not an integer", *source)
                    .with_label(label(format!("index has type {}", index.type_()), index)),
            );
        }
        self.visit_expr(index)
    }

    fn visit_call(
        &mut self,
        _: &'a Path,
        arguments: &'a [Expr<Self::Type>],
        _: &'a Source,
        _: &'a Self::Type,
    ) -> Self::Output {
        for argument in arguments {
            self.visit_expr(argument)?;
        }
        Ok(())
    }

    fn visit_create_array(
        &mut self,
        fields: &'a [Expr<Self::Type>],
        _: &'a Source,
        _: &'a Typed,
    ) -> Self::Output {
        for field in fields {
            self.visit_expr(field)?;
        }
        Ok(())
    }

    fn visit_create_struct(
        &mut self,
        _: &'a Path,
        fields: &'a [(Identifier, Expr<Self::Type>)],
        _: &'a Source,
        _: &'a Typed,
    ) -> Self::Output {
        for (_, init) in fields {
            self.visit_expr(init)?;
        }
        Ok(())
    }

    fn visit_ternary(
        &mut self,
        condition: &'a Expr<Self::Type>,
        if_branch: &'a Expr<Self::Type>,
        else_branch: &'a Expr<Self::Type>,
        _: &'a Source,
        _: &'a Self::Type,
    ) -> Self::Output {
        self.visit_expr(condition)?;
        self.visit_expr(if_branch)?;
        self.visit_expr(else_branch)
    }

    fn visit_literal(&mut self, value: &'a Origin<Literal>, type_: &'a Self::Type) -> Self::Output {
        with_collapsed_links(type_, |type_| match value.kind() {
            Literal::Int(_) => {
                if type_.is_unbound() {
                    Err(Error::from(vec![
                        diagnostic("type annotations needed", value.source()).with_label(label(
                            "exact size (e.g. i64) must be known here",
                            value.source(),
                        )),
                        Diagnostic::help()
                            .with_message("bind the expression with let to a congrete type")
                            .with_label(primary(value.source())),
                    ]))
                } else if !type_.is_int() {
                    error(diagnostic(
                        format!("expected {}, got AnyInt", type_),
                        value.source(),
                    ))
                } else {
                    Ok(())
                }
            }
            Literal::Float(_) => {
                if type_.is_unbound() {
                    Err(Error::from(vec![
                        diagnostic("type annotations needed", value.source()).with_label(label(
                            "exact size (e.g. f64) must be known here",
                            value.source(),
                        )),
                        Diagnostic::help()
                            .with_message("bind the expression with let to a congrete type")
                            .with_label(primary(value.source())),
                    ]))
                } else if !type_.is_float() {
                    error(diagnostic(
                        format!("expected {}, got AnyFloat", type_),
                        value.source(),
                    ))
                } else {
                    Ok(())
                }
            }
            _ => Ok(()),
        })
    }

    fn visit_variable(&mut self, _: &'a Path, _: &'a Self::Type) -> Self::Output {
        Ok(())
    }
}
