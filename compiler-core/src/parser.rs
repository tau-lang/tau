//! Parses the input to an abstract syntax tree (ast)

use crate::{
    ast::{
        Location, UntypedDecl, UntypedExpr, UntypedStmt,
        ast_type::{AstType, AstTypeDecl},
        declaration::{DeclKind, FuncDecl, FuncModifiers, StructDecl},
        identifier::{Identifier, Path},
        origin::Origin,
        prelude::*,
        statement::StmtKind,
    },
    error::{Error, Result, diagnostic, error, label},
    lexer::{Source, Token, TokenType},
    type_::{prelude::*, primitive::Primitive},
};
use codespan_reporting::diagnostic::Diagnostic;
use std::{
    iter::{Iterator, Peekable},
    sync::Arc,
};

/// Pratt parser inspired after the following block post:
/// <https://matklad.github.io/2020/04/13/simple-but-powerful-pratt-parsing.html>
pub struct Parser<I: Iterator<Item = Result<Token>>> {
    /// The token iterator. This is generally the Lexer, but by making it
    /// generic, we allow any type of token iterator.
    tokens: Peekable<I>,
}

impl<I> Parser<I>
where
    I: Iterator<Item = Result<Token>>,
{
    /// Creates a new parser from the given token iterator.
    ///
    /// # Examples
    ///
    /// ```
    /// use tau_core::parser::Parser;
    ///
    /// let tokens = vec![].into_iter();
    /// let parser = Parser::new(tokens);
    /// ```
    pub fn new(tokens: I) -> Parser<I> {
        Parser {
            tokens: tokens.peekable(),
        }
    }

    /// Parses an ast by consuming all tokens from the iterator.
    ///
    /// # Examples
    ///
    /// ```
    /// use tau_core::{lexer::Lexer, parser::Parser};
    ///
    /// let program = r#"
    /// fn main() {
    ///     puts("Hello World!");
    /// }
    /// "#;
    /// let file_id = 0;
    /// let lexer = Lexer::new(program, file_id);
    /// let result = Parser::new(lexer).parse();
    /// assert!(result.is_ok());
    /// let ast = result.unwrap();
    /// assert_eq!(ast.len(), 1);
    /// ```
    pub fn parse(mut self) -> Result<Vec<UntypedDecl>> {
        let mut declarations = Vec::new();
        let mut errors = Error::default();
        while self.has_next() {
            match self.decl() {
                Ok(declaration) => declarations.push(declaration),
                Err(error) => {
                    errors.extend(error);
                    self.unwind_decl();
                }
            }
        }
        if errors.is_empty() {
            Ok(declarations)
        } else {
            Err(errors)
        }
    }

    /// Parses a single declaration, starting at the current position.
    /// Valid declarations are:
    /// - Functions
    /// - Structs
    /// - Imports (not fully implemented)
    /// - Constants (not fully implemented, may be replaced by static)
    ///
    /// Each declaration can have modifiers. Valid modifiers are:
    /// - Extern
    /// - Io (unimplemented)
    /// - Public (coming soon)
    pub fn decl(&mut self) -> Result<UntypedDecl> {
        let token = self.advance()?;
        if token.token_type() == &TokenType::Eof {
            return error(diagnostic("found eof but expected a token", &token));
        }
        match token.token_type() {
            TokenType::Const => self.decl_const(token),
            TokenType::Extern => self.decl_modifier(
                token,
                FuncModifiers {
                    is_extern: true,
                    ..Default::default()
                },
            ),
            TokenType::Io => self.decl_modifier(
                token,
                FuncModifiers {
                    is_io: true,
                    ..Default::default()
                },
            ),
            TokenType::Function => self.decl_function(token.clone(), FuncModifiers::default()),
            TokenType::Import => self.decl_import(token),
            TokenType::Struct => self.decl_struct(token),
            token_type => error(diagnostic(
                format!("found {} expected declaration", token_type),
                &token,
            )),
        }
    }

    fn decl_const(&mut self, start: Token) -> Result<UntypedDecl> {
        let (name, type_) = with_source(self.decl_type_def(), &start)?;
        self.consume(&TokenType::Set)?;
        let initializer = with_source(self.expr(), &start)?;
        let end = self.consume(&TokenType::Semicolon)?;
        let source = start.merge(&end);
        Ok(UntypedDecl::new(
            DeclKind::Const {
                name,
                type_,
                initializer,
            },
            source,
        ))
    }

    fn decl_modifier(&mut self, start: Token, modifiers: FuncModifiers) -> Result<UntypedDecl> {
        let token = with_source(self.advance(), &start)?;
        match token.token_type() {
            TokenType::Extern => {
                if modifiers.is_extern {
                    error(diagnostic("function is already extern", &token))
                } else {
                    self.decl_modifier(
                        start,
                        FuncModifiers {
                            is_extern: true,
                            ..modifiers
                        },
                    )
                }
            }
            TokenType::Io => {
                if modifiers.is_io {
                    error(diagnostic("function is already io", &token))
                } else {
                    self.decl_modifier(
                        start,
                        FuncModifiers {
                            is_io: true,
                            ..modifiers
                        },
                    )
                }
            }
            TokenType::Function => self.decl_function(start, modifiers),
            _ => error(diagnostic(
                "unexpected return type, expected modifier or function",
                &token,
            )),
        }
    }

    fn decl_function(&mut self, start: Token, modifiers: FuncModifiers) -> Result<UntypedDecl> {
        let name = self.advance()?;
        if !name.token_type().is_identifier() {
            return error(diagnostic("expected an function identifier", &name));
        }

        let open = self.consume(&TokenType::ParenLeft)?;
        let mut params = Vec::new();
        while *self.peek()?.token_type() != TokenType::ParenRight {
            params.push(with_source(self.decl_type_def(), &open)?);
            if *with_source(self.peek(), &open)?.token_type() != TokenType::ParenRight {
                self.consume(&TokenType::Comma)?;
            }
        }
        let open = self.consume(&TokenType::ParenRight)?;

        let return_type = AstTypeDecl::from(
            if *with_source(self.peek(), &open)?.token_type() == TokenType::To {
                self.consume(&TokenType::To)?;
                self.decl_type()?
            } else {
                (AstType::Primitive(Primitive::Void), open.source())
            },
        );

        let (body, end) = if modifiers.is_extern {
            let end = self.consume(&TokenType::Semicolon)?;
            (Default::default(), end.source())
        } else {
            self.decl_body()?
        };

        let source = start.source().merge(end);
        Ok(UntypedDecl::new(
            DeclKind::Func(FuncDecl {
                name: Identifier::try_from(name)?,
                return_type,
                params,
                body,
                modifiers,
            }),
            source,
        ))
    }

    fn decl_body(&mut self) -> Result<(Vec<UntypedStmt>, Source)> {
        let has_brace = self.peek()?.token_type() == &TokenType::BraceLeft;
        if has_brace {
            let start = self.consume(&TokenType::BraceLeft)?;
            let body = self.stmt_list()?;
            let end = with_source(self.consume(&TokenType::BraceRight), &start)?;
            Ok((body, start.merge(&end)))
        } else {
            self.decl_expr_body()
        }
    }

    fn decl_expr_body(&mut self) -> Result<(Vec<UntypedStmt>, Source)> {
        let start = self.consume(&TokenType::Set)?;
        let mut body = Vec::new();
        let has_let = *with_source(self.peek(), &start)?.token_type() == TokenType::Let;
        if has_let {
            let open = self.advance()?;
            while *with_source(self.peek(), &open)?.token_type() != TokenType::In {
                body.push(self.stmt_let(true)?);
            }
            with_source(self.consume(&TokenType::In), &open)?;
        }
        let value = self.expr()?;
        let source = value.source();
        body.push(return_(Some(value), source));
        Ok((body, start.source().merge(source)))
    }

    fn decl_import(&mut self, start: Token) -> Result<UntypedDecl> {
        let mut path = Vec::new();
        loop {
            path.push(Identifier::try_from(self.advance()?)?);
            if *self.peek()?.token_type() == TokenType::Dot {
                self.advance()?;
            } else {
                break;
            }
        }
        let end = self.consume(&TokenType::Semicolon)?;
        let source = start.merge(&end);
        Ok(UntypedDecl::new(DeclKind::Import(path), source))
    }

    fn decl_struct(&mut self, start: Token) -> Result<UntypedDecl> {
        let name = self.advance()?;
        if !name.token_type().is_identifier() {
            return error(diagnostic("expected a struct identifier", &name));
        };
        self.consume(&TokenType::BraceLeft)?;

        let mut fields = Vec::new();
        while self.peek()?.token_type().is_identifier() {
            let (field_name, field_type) = self.decl_type_def()?;
            fields.push((field_name, field_type));
            if *self.peek()?.token_type() == TokenType::Comma {
                self.consume(&TokenType::Comma)?;
            }
        }

        let end = self.consume(&TokenType::BraceRight)?;
        let source = start.merge(&end);
        let name = Identifier::try_from(name)?;
        Ok(UntypedDecl::new(
            DeclKind::Struct(StructDecl { name, fields }),
            source,
        ))
    }

    fn decl_type_def(&mut self) -> Result<(Identifier, AstTypeDecl<Untyped>)> {
        let name = Identifier::try_from(self.advance()?)?;
        self.consume(&TokenType::Colon)?;
        let type_def = self.decl_type()?;
        Ok((name, AstTypeDecl::from(type_def)))
    }

    fn decl_type(&mut self) -> Result<(AstType, Source)> {
        let next = self.advance()?;
        match next.token_type() {
            TokenType::Star => {
                let (type_, source) = self.decl_type()?;
                Ok((
                    AstType::Ptr {
                        type_: Box::new(type_),
                    },
                    next.source().merge(source),
                ))
            }
            TokenType::BracketLeft => {
                let (inner, source) = self.decl_type()?;
                self.consume(&TokenType::Semicolon)?;
                let size = self.advance()?;
                let size = match size.token_type() {
                    TokenType::Int(size) => *size as u32,
                    _ => {
                        return error(diagnostic("array size type only accepts ints", size));
                    }
                };
                self.consume(&TokenType::BracketRight)?;
                Ok((
                    AstType::Array {
                        type_: Box::new(inner),
                        size,
                    },
                    next.source().merge(source),
                ))
            }
            TokenType::Identifier(_) => {
                // We may add arguments when we support generics. Until then the
                // arguments are always empty.
                let source = next.source();
                let identifier = Identifier::try_from(next)?;
                let ast_type = match identifier.symbol().as_str() {
                    "str" => AstType::Primitive(Primitive::Str),
                    "bool" => AstType::Primitive(Primitive::Bool),
                    "void" => AstType::Primitive(Primitive::Void),
                    "char" => AstType::Primitive(Primitive::Char),
                    "u8" => AstType::Primitive(Primitive::U8),
                    "u16" => AstType::Primitive(Primitive::U16),
                    "u32" => AstType::Primitive(Primitive::U32),
                    "u64" => AstType::Primitive(Primitive::U64),
                    "usize" => AstType::Primitive(Primitive::USize),
                    "i8" => AstType::Primitive(Primitive::I8),
                    "i16" => AstType::Primitive(Primitive::I16),
                    "i32" => AstType::Primitive(Primitive::I32),
                    "i64" => AstType::Primitive(Primitive::I64),
                    "isize" => AstType::Primitive(Primitive::ISize),
                    "f32" => AstType::Primitive(Primitive::F32),
                    "f64" => AstType::Primitive(Primitive::F64),
                    _ => AstType::Named {
                        name: Path::new(identifier),
                    },
                };
                Ok((ast_type, source))
            }
            TokenType::ParenLeft => {
                let mut arguments = Vec::new();
                while *self.peek()?.token_type() != TokenType::ParenRight {
                    self.consume(&TokenType::Comma)?;
                    let (argument, _) = self.decl_type()?;
                    arguments.push(argument);
                    if *self.peek()?.token_type() != TokenType::ParenRight {
                        self.consume(&TokenType::ParenRight)?;
                    }
                }
                self.consume(&TokenType::ParenRight)?;
                self.consume(&TokenType::To)?;
                let (return_, _) = self.decl_type()?;
                let end = self.consume(&TokenType::ParenRight)?;
                Ok((
                    AstType::Fn {
                        arguments,
                        return_: Box::new(return_),
                    },
                    next.merge(&end),
                ))
            }
            _ => error(diagnostic("expected a type definition", &next)),
        }
    }

    /// Parses a single statement, starting at the current position. Tau
    /// currently supports the following statements:
    /// - Let bindings
    /// - While
    /// - If
    /// - Blocks
    /// - Expression statements like function calls
    /// - Return (not fully implemented)
    /// - Break (not fully implemented)
    /// - For (syntax will change)
    pub fn stmt(&mut self) -> Result<UntypedStmt> {
        let peek = self.peek()?;
        match peek.token_type() {
            TokenType::BraceLeft => self.stmt_block(),
            TokenType::Let => self.stmt_let(false),
            TokenType::Return => {
                let start = self.advance()?;
                let expr = if self.peek()?.token_type() == &TokenType::Semicolon {
                    None
                } else {
                    Some(self.expr()?)
                };
                let end = self.consume(&TokenType::Semicolon)?;
                let source = start.merge(&end);
                Ok(return_(expr, source))
            }
            TokenType::Break => {
                let start = self.advance()?;
                let end = self.consume(&TokenType::Semicolon)?;
                let source = start.merge(&end);
                Ok(break_(source))
            }
            TokenType::For => self.stmt_for(),
            TokenType::If => self.stmt_if(),
            TokenType::While => self.stmt_while(),
            _ => {
                let expr = self.expr()?;
                let source = if self.peek()?.token_type() == &TokenType::Semicolon {
                    let end = self.consume(&TokenType::Semicolon)?;
                    expr.merge(&end)
                } else {
                    // TODO: Add yield keyword
                    expr.source()
                };
                Ok(expr_stmt(expr, source))
            }
        }
    }

    fn stmt_list(&mut self) -> Result<Vec<UntypedStmt>> {
        let mut statements = Vec::new();
        let mut errors = Error::default();
        while self.has_next() && *self.peek()?.token_type() != TokenType::BraceRight {
            match self.stmt() {
                Ok(statement) => statements.push(statement),
                Err(error) => {
                    errors.extend(error);
                    self.unwind_stmt();
                }
            }
        }
        if errors.is_empty() {
            Ok(statements)
        } else {
            Err(errors)
        }
    }

    fn stmt_block(&mut self) -> Result<UntypedStmt> {
        let start = self.advance()?;
        let statements = self.stmt_list()?;
        let end = self.consume(&TokenType::BraceRight)?;
        let source = start.merge(&end);
        Ok(UntypedStmt::new(StmtKind::Block { statements }, source))
    }

    /// Parses a single let statement. A let statement is of the form:
    ///
    /// ```text
    /// `let` identifier (`:` type)? `=` expr
    /// ```
    ///
    /// Alternativly, currently only available for functions there exists the
    /// let/in syntax:
    ///
    /// ```text
    /// `let`
    ///   (stmt_let)+
    /// `in`
    ///   expr
    /// ```
    ///
    /// Not every let statement has its own let token. The keyword may already
    /// be consumed by the parser at a previous step. Therefore it may be
    /// skipped by setting the skip let arg to true.
    fn stmt_let(&mut self, skip_let: bool) -> Result<UntypedStmt> {
        let (start, name) = if skip_let {
            let next = self.advance()?;
            (next.clone(), next)
        } else {
            (self.advance()?, self.advance()?)
        };
        if !name.token_type().is_identifier() {
            return error(diagnostic("expected a variable identifier", &name));
        }
        let declared = if *self.peek()?.token_type() != TokenType::Set {
            self.consume(&TokenType::Colon)?;
            Some(AstTypeDecl::from(self.decl_type()?))
        } else {
            None
        };
        self.consume(&TokenType::Set)?;
        let initializer = self.expr()?;
        self.consume(&TokenType::Semicolon)?;
        let source = start.merge(&initializer);
        Ok(let_(
            Identifier::try_from(name)?,
            declared,
            initializer,
            source,
            (),
        ))
    }

    /// Parses a single for statement. A for statement is of the form:
    ///
    /// ```text
    /// `for` `(` initialiser `;` condition `;` increment `)` `{`
    ///     body
    /// `}`
    /// ```
    ///
    /// This is syntatic sugar for a while loop.
    fn stmt_for(&mut self) -> Result<UntypedStmt> {
        let start = self.advance()?;
        self.consume(&TokenType::ParenLeft)?;
        let initializer = self.stmt_let(true)?;
        let condition = self.expr()?;
        self.consume(&TokenType::Semicolon)?;
        let increment = self.expr()?;
        self.consume(&TokenType::ParenRight)?;

        self.consume(&TokenType::BraceLeft)?;
        let mut body = self.stmt_list()?;
        let end = self.consume(&TokenType::BraceRight)?;
        let source = increment.source();
        let increment = expr_stmt(increment, source);
        body.push(increment);

        let source = start.merge(&end);
        let statements = vec![initializer, while_(condition, body, source)];
        Ok(block(statements, source))
    }

    fn stmt_if(&mut self) -> Result<UntypedStmt> {
        let start = self.consume(&TokenType::If)?;
        self.consume(&TokenType::ParenLeft)?;
        let condition = self.expr()?;
        self.consume(&TokenType::ParenRight)?;
        self.consume(&TokenType::BraceLeft)?;
        let if_branch = self.stmt_list()?;
        let end = self.consume(&TokenType::BraceRight)?;
        let (else_branch, source) = if *self.peek()?.token_type() == TokenType::Else {
            self.consume(&TokenType::Else)?;
            let (else_branch, end) = if *self.peek()?.token_type() == TokenType::If {
                let if_branch = self.stmt_if()?;
                let source = if_branch.source();
                (vec![if_branch], source)
            } else {
                self.consume(&TokenType::BraceLeft)?;
                let else_branch = self.stmt_list()?;
                let end = self.consume(&TokenType::BraceRight)?;
                (else_branch, end.source())
            };
            let source = start.source().merge(end);
            (Some(else_branch), source)
        } else {
            let source = start.merge(&end);
            (None, source)
        };
        Ok(if_(condition, if_branch, else_branch, source))
    }

    fn stmt_while(&mut self) -> Result<UntypedStmt> {
        let start = self.advance()?;
        self.consume(&TokenType::ParenLeft)?;
        let condition = self.expr()?;
        self.consume(&TokenType::ParenRight)?;
        self.consume(&TokenType::BraceLeft)?;
        let body = self.stmt_list()?;
        let end = self.consume(&TokenType::BraceRight)?;
        let source = start.merge(&end);
        Ok(while_(condition, body, source))
    }

    /// Parses a new expression starting with 0 binding power. The binding power
    /// (also called operator precedence) tells the parser how strong an
    /// operator binds its surrounding expressions. Operators with a high
    /// binding power are evaluated first. Tau has different types of operators
    /// like prefix, infix and postfix operators.
    ///
    /// The following table shows all operators with there type sorted after
    /// binding power. If a binding power is followed by a plus, this indicates
    /// that only expressions with higher binding power can follow. Please note
    /// that some tokens like plus can be both used as an prefix and infix
    /// operator.
    ///
    /// | Operators | Type | Binding Power |
    /// | --- | --- |  -- |
    /// | `!` | Prefix | 1 |
    /// | `=`, `+=`, `-=`, `*=`, `/=` (Assign) | Infix | 1+ |
    /// | `&&`, `\|\|`, `\|` (Logic) | Infix | 3+ |
    /// | `<`, `>`, `<=`, `>=`, `==`, `!=` | Infix | 5+ |
    /// | `+`, `-` (Sign) | Prefix | 6 |
    /// | `+`, `-`, `%` | Infix | 7+ |
    /// | `*`, `/` | Infix | 9+ |
    /// | `[]`, `()`, `.` | Postfix | 11 |
    /// | `*`, `&` (Ref & Deref) | Prefix | 14 |
    pub fn expr(&mut self) -> Result<UntypedExpr> {
        self.expr_bp(0)
    }

    /// Parses the next expression starting with the given minimum binding
    /// power. The binding power is required for the pratt parsing algorithm
    /// that we use.
    fn expr_bp(&mut self, min_bp: u8) -> Result<UntypedExpr> {
        let next = self.advance()?;
        let mut lhs = self.expr_lhs(next)?;
        while self.has_next() {
            let op = self.peek()?.token_type();
            if let Some(l_bp) = Parser::<I>::postfix_binding_power(op) {
                // If current binding power is below minimum, we return the left
                // hand side expression
                if l_bp < min_bp {
                    break;
                }
                let next = self.advance()?;
                match next.token_type() {
                    TokenType::BracketLeft => {
                        lhs = self.expr_index_array(lhs)?;
                    }
                    TokenType::Dot => {
                        lhs = self.expr_access_struct(lhs)?;
                    }
                    TokenType::ParenLeft => {
                        // TODO: find name for lookup or refactor call lookups
                        // lhs = self.expr_call(CallLookup::adl(lhs))?;
                        todo!()
                    }
                    unexpected => unreachable!("Unexpected operator: {}", unexpected),
                }
            } else if let Some((l_bp, r_bp)) = Parser::<I>::infix_binding_power(op) {
                // If current binding power is below minimum, we return the left
                // hand side expression
                if l_bp < min_bp {
                    break;
                }
                lhs = self.expr_binary(lhs, r_bp)?;
            } else {
                // We reached a token that is not an operator and stop
                break;
            }
        }

        Ok(lhs)
    }

    /// Parses the left hand side of a expression.
    fn expr_lhs(&mut self, next: Token) -> Result<UntypedExpr> {
        match next.token_type() {
            TokenType::Bool(_) | TokenType::Int(_) | TokenType::Float(_) | TokenType::String(_) => {
                self.expr_literal(next)
            }
            TokenType::Identifier(_) => self.expr_identifier(next),
            TokenType::VSelf => self.expr_self(next),
            TokenType::Add | TokenType::Sub | TokenType::Not | TokenType::Star | TokenType::Ref => {
                self.expr_unary(next)
            }
            TokenType::ParenLeft => self.expr_grouping(),
            TokenType::BracketLeft => self.expr_create_array(next),
            TokenType::If => self.expr_ternary(next),
            x => error(diagnostic(
                format!("found {} expected expression", x),
                &next,
            ))?,
        }
    }

    /// Parses an unary expression.
    ///
    /// ```txt
    /// unary_op expr
    /// ```
    fn expr_unary(&mut self, op: Token) -> Result<UntypedExpr> {
        let r_bp = Parser::<I>::prefix_binding_power(op.token_type());
        let expr = self.expr_bp(r_bp)?;
        let unary_op = Origin::try_from(op)?;
        Ok(unary(unary_op, expr, ()))
    }

    /// Parses a binary expression.
    ///
    /// ```txt
    /// expr binary_op expr
    /// ```
    fn expr_binary(&mut self, left: UntypedExpr, bp: u8) -> Result<UntypedExpr> {
        let operator = self.advance()?;
        let right = self.expr_bp(bp)?;
        let operator = Origin::try_from(operator)?;
        Ok(binary(left, operator, right, ()))
    }

    /// Parses an function call. The path is the qualified or unqualified path
    /// to the function that gets called.
    ///
    /// ```txt
    /// path "(" (expr ("," expr)*)? ")"
    /// ```
    fn expr_call(&mut self, path: Path) -> Result<UntypedExpr> {
        let mut arguments = Vec::new();
        while *self.peek()?.token_type() != TokenType::ParenRight {
            arguments.push(self.expr()?);
            if *self.peek()?.token_type() != TokenType::ParenRight {
                self.consume(&TokenType::Comma)?;
            }
        }
        let end = self.consume(&TokenType::ParenRight)?;
        let source = path.merge(&end);
        Ok(call(path, arguments, source, ()))
    }

    /// Parses an index array operation.
    ///
    /// ```txt
    /// object "[" index "]"
    /// ```
    fn expr_index_array(&mut self, object: UntypedExpr) -> Result<UntypedExpr> {
        let index = self.expr()?;
        let end = self.consume(&TokenType::BracketRight)?;
        let source = object.merge(&end);

        Ok(index_array(object, index, source, ()))
    }

    /// Parses an struct access operation.
    ///
    /// ```txt
    /// left "." right
    /// ```
    fn expr_access_struct(&mut self, left: UntypedExpr) -> Result<UntypedExpr> {
        let right = self.advance()?;
        let right = Identifier::try_from(right)?;
        Ok(access_struct(left, right, ()))
    }

    /// Parses an array creation.
    ///
    /// ```txt
    /// "[" expr ("," expr)* ","? "]"
    /// ```
    fn expr_create_array(&mut self, start: Token) -> Result<UntypedExpr> {
        let mut fields = Vec::new();
        while *self.peek()?.token_type() != TokenType::BracketRight {
            fields.push(self.expr()?);
            if *self.peek()?.token_type() != TokenType::BracketRight {
                self.consume(&TokenType::Comma)?;
            }
        }
        let end = self.consume(&TokenType::BracketRight)?;

        let source = start.merge(&end);
        Ok(create_array(fields, source, ()))
    }

    /// Parses a struct creation.
    ///
    /// ```txt
    /// path "{" (name "=" expr)? ("," name "=" expr)* ","? "}"
    /// ```
    fn expr_create_struct(&mut self, name: Path) -> Result<UntypedExpr> {
        let current = self.consume(&TokenType::BraceLeft)?;
        let mut fields = Vec::new();
        while *self.peek()?.token_type() != TokenType::BraceRight {
            let name = self.advance()?;
            if !name.token_type().is_identifier() {
                return error(diagnostic(
                    "expected field name identifier for the struct",
                    &name,
                ));
            }
            self.consume(&TokenType::Set)?;
            let expr = self.expr()?;
            let field = (Identifier::try_from(name)?, expr);
            fields.push(field);
            if *self.peek()?.token_type() != TokenType::BraceRight {
                self.consume(&TokenType::Comma)?;
            }
        }
        self.consume(&TokenType::BraceRight)?;
        let source = name.merge(&current);

        Ok(create_struct(name, fields, source, ()))
    }

    fn expr_grouping(&mut self) -> Result<UntypedExpr> {
        // Parse a new expression from the top
        let lhs = self.expr();
        // Consume the ending parenthesis
        self.consume(&TokenType::ParenRight)?;
        lhs
    }

    fn expr_identifier(&mut self, next: Token) -> Result<UntypedExpr> {
        let name = Identifier::try_from(next)?;
        let mut path = Path::new(name);

        loop {
            match *self.peek()?.token_type() {
                TokenType::BraceLeft => {
                    break self.expr_create_struct(path);
                }
                TokenType::ParenLeft => {
                    self.consume(&TokenType::ParenLeft)?;
                    break self.expr_call(path);
                }
                TokenType::Access => {
                    self.consume(&TokenType::Access)?;
                    let name = Identifier::try_from(self.advance()?)?;
                    path.join(name);
                }
                _ => {
                    break Ok(variable(path, ()));
                }
            }
        }
    }

    fn expr_ternary(&mut self, start: Token) -> Result<UntypedExpr> {
        self.consume(&TokenType::ParenLeft)?;
        let condition = self.expr()?;
        self.consume(&TokenType::ParenRight)?;
        self.consume(&TokenType::BraceLeft)?;
        let if_branch = self.expr()?;
        self.consume(&TokenType::BraceRight)?;
        self.consume(&TokenType::Else)?;
        self.consume(&TokenType::BraceLeft)?;
        let else_branch = self.expr()?;
        let end = self.consume(&TokenType::BraceRight)?;
        let source = start.merge(&end);
        Ok(ternary(condition, if_branch, else_branch, source, ()))
    }

    fn expr_literal(&mut self, next: Token) -> Result<UntypedExpr> {
        Ok(literal(Origin::try_from(next)?, ()))
    }

    fn expr_self(&mut self, next: Token) -> Result<UntypedExpr> {
        let name = Identifier::try_from(next)?;
        let path = Path::new(name);
        Ok(variable(path, ()))
    }

    fn unwind_decl(&mut self) {
        // We unwind the parsed util we reached a token that starts a
        // declaration or reach the end of file.
        while match self.peek() {
            Ok(v) => !matches!(
                v.token_type(),
                &TokenType::Import
                    | &TokenType::Io
                    | &TokenType::Extern
                    | &TokenType::Function
                    | &TokenType::Struct
            ),
            Err(_) => false,
        } {
            self.advance().unwrap();
        }
    }

    fn unwind_stmt(&mut self) {
        let mut open = 0;
        while let Ok(v) = self.advance() {
            match v.token_type() {
                &TokenType::BraceLeft => open += 1,
                &TokenType::BraceRight => {
                    open -= 1;
                    if open <= 0 {
                        break;
                    }
                }
                &TokenType::Semicolon => break,
                _ => {}
            }
        }
    }

    fn prefix_binding_power(operator: &TokenType) -> u8 {
        match operator {
            TokenType::Not => 1,
            TokenType::Add | TokenType::Sub => 6,
            TokenType::Ref | TokenType::Star => 14,
            unexpected => unreachable!("Unexpected operator: {}", unexpected),
        }
    }

    fn infix_binding_power(operator: &TokenType) -> Option<(u8, u8)> {
        match operator {
            TokenType::Set
            | TokenType::SetAdd
            | TokenType::SetSub
            | TokenType::SetMul
            | TokenType::SetDiv => Some((1, 2)),
            TokenType::And | TokenType::Or | TokenType::Vbar => Some((3, 4)),
            TokenType::Low
            | TokenType::Leq
            | TokenType::Eq
            | TokenType::Gre
            | TokenType::Geq
            | TokenType::Neq => Some((5, 6)),
            TokenType::Add | TokenType::Sub | TokenType::Mod => Some((7, 8)),
            TokenType::Star | TokenType::Div => Some((9, 10)),
            _ => None,
        }
    }

    fn postfix_binding_power(operator: &TokenType) -> Option<u8> {
        match operator {
            // The BraceRight token type is not included here,
            // because we expect that it should only end a statement.
            TokenType::BracketLeft | TokenType::ParenLeft | TokenType::Dot => Some(11),
            _ => None,
        }
    }

    /// Checks if the next token has the expected token type. If not, throws an
    /// error. Otherwise it consumes and returns the next token.
    fn consume(&mut self, expected: &TokenType) -> Result<Token> {
        let next = self.advance()?;
        if next.token_type() != expected {
            // The consumed token was not of the expected type
            return error(diagnostic(
                format!(
                    "expected {} but found {}",
                    expected.clone(),
                    next.token_type()
                ),
                &next,
            ));
        }
        Ok(next)
    }

    /// Returns and consumes the next token. Throws an error if no next
    /// token exists or if the underlying token iterator had an error.
    fn advance(&mut self) -> Result<Token> {
        self.tokens
            .next()
            .ok_or_else(|| Error::new(Diagnostic::error().with_message("unexpected eof")))?
    }

    /// Returns but does not consume the next token. Throws an error if no next
    /// token exists or if the underlying token iterator had an error.
    fn peek(&mut self) -> Result<&Token> {
        self.tokens
            .peek()
            .ok_or_else(|| Error::new(Diagnostic::error().with_message("unexpected eof")))?
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Returns true if any tokens are left, otherwise false.
    fn has_next(&mut self) -> bool {
        self.tokens.peek().is_some()
    }
}

/// If the result is an error, adds the given source to the last diagnostic.
/// This is used to add a source location to eof errors that normally don't have
/// a meaningful location.
fn with_source<T>(result: Result<T>, source: impl Into<Source>) -> Result<T> {
    result.map_err(|mut error: Error| {
        error.add_label(label("unclosed token", source));
        error
    })
}
