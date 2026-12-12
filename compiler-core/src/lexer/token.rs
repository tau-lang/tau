use crate::{
    ast::{
        Location,
        identifier::Identifier,
        origin::{BinaryOp, Literal, Origin, UnaryOp},
    },
    error::{self, FileId, diagnostic},
    lexer::source::Source,
};
use codespan_reporting::diagnostic::{Diagnostic, Label};
use std::fmt::{self, Debug, Display};
use symbol_table::{GlobalSymbol, static_symbol};

#[derive(Debug, Clone, PartialEq)]
#[allow(dead_code)]
pub enum TokenType {
    // Brackets
    ParenLeft,    // (
    ParenRight,   // )
    BraceLeft,    // {
    BraceRight,   // }
    BracketLeft,  // [
    BracketRight, // ]

    // Punctuation
    Dot,
    Comma,     // ,
    Colon,     // :
    Access,    // ::
    Semicolon, // ;
    To,        // ->

    // Operators
    Add,
    Sub,
    Div,
    Star,
    Set,
    SetAdd,
    SetSub,
    SetMul,
    SetDiv,
    Mod,
    Low,
    Gre,
    Geq,
    Leq,
    Eq,
    Neq,
    Not,
    And,
    Or,
    Vbar,
    Ref,

    // Keywords
    Import,
    Io,
    In,
    Function,
    Struct,
    Enum,
    If,
    Else,
    While,
    For,
    Match,
    Let,
    Const,
    Extern,
    Return,
    Break,
    VSelf,

    // Literal
    Bool(bool),
    Int(u64),
    Float(f64),
    String(String),

    // Identifiers, e.g types and variables
    Identifier(GlobalSymbol),

    // Misc
    Eof,
}

impl TokenType {
    pub fn is_identifier(&self) -> bool {
        matches!(self, Self::Identifier(_))
    }
}

impl Display for TokenType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> Result<(), fmt::Error> {
        match self {
            // Brackets
            Self::ParenLeft => write!(f, "'('"),    // (
            Self::ParenRight => write!(f, "')'"),   // )
            Self::BraceLeft => write!(f, "'{{'"),   // {
            Self::BraceRight => write!(f, "'}}'"),  // }
            Self::BracketLeft => write!(f, "'['"),  // [
            Self::BracketRight => write!(f, "']'"), // ]

            // Punctuation
            Self::Dot => write!(f, "'.'"),
            Self::Comma => write!(f, "','"),     // ,
            Self::Colon => write!(f, "':'"),     // :
            Self::Access => write!(f, "'::'"),   // ::
            Self::Semicolon => write!(f, "';'"), // ;
            Self::To => write!(f, "'->'"),       // ->

            // Operators
            Self::Add => write!(f, "'+'"),
            Self::Sub => write!(f, "'-'"),
            Self::Div => write!(f, "'/'"),
            Self::Star => write!(f, "'*'"),
            Self::Set => write!(f, "'='"),
            Self::SetAdd => write!(f, "'+='"),
            Self::SetSub => write!(f, "'-='"),
            Self::SetMul => write!(f, "'*='"),
            Self::SetDiv => write!(f, "'/='"),
            Self::Mod => write!(f, "'%'"),
            Self::Low => write!(f, "'<'"),
            Self::Gre => write!(f, "'>'"),
            Self::Geq => write!(f, "'>='"),
            Self::Leq => write!(f, "'<='"),
            Self::Eq => write!(f, "'=='"),
            Self::Neq => write!(f, "'!='"),
            Self::Not => write!(f, "'!'"),
            Self::And => write!(f, "'&&'"),
            Self::Or => write!(f, "'||'"),
            Self::Vbar => write!(f, "'|'"),
            Self::Ref => write!(f, "'&'"),

            // Keywords
            Self::Import => write!(f, "'import'"),
            Self::Io => write!(f, "'io'"),
            Self::In => write!(f, "'in'"),
            Self::Function => write!(f, "'fn'"),
            Self::Struct => write!(f, "'struct'"),
            Self::Enum => write!(f, "'enum'"),
            Self::If => write!(f, "'if'"),
            Self::Else => write!(f, "'else'"),
            Self::While => write!(f, "'while'"),
            Self::For => write!(f, "'for'"),
            Self::Match => write!(f, "'match'"),
            Self::Let => write!(f, "'let'"),
            Self::Const => write!(f, "'const'"),
            Self::Extern => write!(f, "'extern'"),
            Self::Return => write!(f, "'return'"),
            Self::Break => write!(f, "'break'"),
            Self::VSelf => write!(f, "'self'"),

            // Literal
            Self::Bool(v) => write!(f, "'{}'", v),
            Self::Int(v) => write!(f, "'{}'", v),
            Self::Float(v) => write!(f, "'{}'", v),
            Self::String(v) => write!(f, "'{}'", v),

            // Identifiers, e.g types and variables
            Self::Identifier(v) => write!(f, "'{}'", v),

            // Misc
            Self::Eof => write!(f, "EOF"),
        }
    }
}

impl TryFrom<TokenType> for BinaryOp {
    type Error = Diagnostic<FileId>;

    fn try_from(value: TokenType) -> Result<Self, Self::Error> {
        Ok(match value {
            TokenType::Add => BinaryOp::Add,
            TokenType::Sub => BinaryOp::Sub,
            TokenType::Div => BinaryOp::Div,
            TokenType::Star => BinaryOp::Mul,
            TokenType::Mod => BinaryOp::Mod,

            TokenType::Set => BinaryOp::Set,
            TokenType::SetAdd => BinaryOp::SetAdd,
            TokenType::SetSub => BinaryOp::SetSub,
            TokenType::SetMul => BinaryOp::SetMul,
            TokenType::SetDiv => BinaryOp::SetDiv,

            TokenType::Eq => BinaryOp::Eq,
            TokenType::Neq => BinaryOp::Neq,

            TokenType::Low => BinaryOp::Low,
            TokenType::Leq => BinaryOp::Leq,
            TokenType::Gre => BinaryOp::Gre,
            TokenType::Geq => BinaryOp::Geq,

            TokenType::And => BinaryOp::And,
            TokenType::Or => BinaryOp::Or,

            _ => return Err(Diagnostic::error().with_message("token is not a binary operator")),
        })
    }
}

impl TryFrom<TokenType> for UnaryOp {
    type Error = Diagnostic<FileId>;

    fn try_from(value: TokenType) -> Result<Self, Self::Error> {
        Ok(match value {
            TokenType::Sub => Self::Neg,
            TokenType::Not => Self::Not,
            TokenType::Ref => Self::Ref,
            TokenType::Star => Self::Deref,

            _ => {
                return Err(Diagnostic::error().with_message("token is not a unary operator"));
            }
        })
    }
}

impl TryFrom<TokenType> for Literal {
    type Error = Diagnostic<FileId>;

    fn try_from(value: TokenType) -> Result<Self, Self::Error> {
        Ok(match value {
            TokenType::Bool(value) => Self::Bool(value),
            TokenType::Int(value) => Self::Int(value),
            TokenType::Float(value) => Self::Float(value),
            TokenType::String(value) => Self::String(value),

            _ => {
                return Err(Diagnostic::error().with_message("token is not a literal"));
            }
        })
    }
}

#[derive(Debug, PartialEq, Clone)]
pub struct Token {
    token_type: TokenType,
    source: Source,
}

impl Token {
    pub fn new(token_type: TokenType, source: Source) -> Token {
        Token { token_type, source }
    }

    pub fn token_type(&self) -> &TokenType {
        &self.token_type
    }
}

impl Location for Token {
    fn source(&self) -> Source {
        self.source
    }
}

impl From<Token> for TokenType {
    fn from(value: Token) -> Self {
        value.token_type
    }
}

impl From<Token> for Source {
    fn from(value: Token) -> Self {
        value.source
    }
}

impl<O> TryFrom<Token> for Origin<O>
where
    O: TryFrom<TokenType, Error = Diagnostic<FileId>> + Debug,
{
    type Error = error::Error;

    fn try_from(value: Token) -> error::Result<Self> {
        let (type_, source) = (value.token_type, value.source);
        let kind = O::try_from(type_).map_err(|e| {
            error::Error::new(e.with_label(Label::primary(source.file_id(), source.range())))
        })?;
        Ok(Self::new(kind, source))
    }
}

impl TryFrom<Token> for Identifier {
    type Error = error::Error;

    fn try_from(token: Token) -> error::Result<Self> {
        Self::try_from(&token)
    }
}

impl TryFrom<&Token> for Identifier {
    type Error = error::Error;

    fn try_from(token: &Token) -> error::Result<Self> {
        match token.token_type() {
            TokenType::Identifier(name) => Ok(Identifier::new(*name, token.source)),
            TokenType::VSelf => Ok(Identifier::new(static_symbol!("self"), token.source)),
            _ => error::error(diagnostic(
                format!("token '{}' is not an identifier", token.token_type()),
                token,
            )),
        }
    }
}
