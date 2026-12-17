//! Reads the tokens from an input

use crate::{
    ast::Location,
    error::{FileId, Result, diagnostic, error},
};
use std::{iter::Peekable, str::CharIndices};

pub mod source;
pub mod token;

pub use source::Source;
pub use token::{Token, TokenType};

/// The lexer reads a source string slice and converts it to tokens. This struct
/// is also an iterator, that reads the next token whenever next is called. The
/// token scanner always assumes that the internal byte offset points to the
/// start of the next token.
#[derive(Clone)]
pub struct Lexer<'a> {
    source: &'a str,
    chars: Peekable<CharIndices<'a>>,
    file_id: FileId,
    start: usize,
    end: usize,
}

impl<'a> Lexer<'a> {
    /// Creates a new lexer with a given source and file id.
    /// The file id is used to track from which file the source originates. If
    /// later an error occurs, this is the id that is used for codespan.
    pub fn new(source: &'a str, file_id: FileId) -> Lexer<'a> {
        Lexer {
            source,
            chars: source.char_indices().peekable(),
            file_id,
            start: 0,
            end: 0,
        }
    }

    /// Scans the input for the next token. Throws an error if it could not
    /// parse a token. This may happen because a string literal was not
    /// terminated or a float literal contained two dots.
    fn scan_token(&mut self) -> Result<Token> {
        self.skip_space();
        self.start = self.end;
        let c = match self.advance() {
            Some(c) => c,
            None => return Ok(Token::new(TokenType::Eof, self.source())),
        };
        let token_type = match c {
            '(' => TokenType::ParenLeft,
            ')' => TokenType::ParenRight,
            '{' => TokenType::BraceLeft,
            '}' => TokenType::BraceRight,
            '[' => TokenType::BracketLeft,
            ']' => TokenType::BracketRight,
            ',' => TokenType::Comma,
            '.' => TokenType::Dot,
            ':' => {
                if self.match_char(':') {
                    TokenType::Access
                } else {
                    TokenType::Colon
                }
            }
            ';' => TokenType::Semicolon,
            '+' => {
                if self.match_char('=') {
                    TokenType::SetAdd
                } else {
                    TokenType::Add
                }
            }
            '-' => {
                if self.match_char('=') {
                    TokenType::SetSub
                } else if self.match_char('>') {
                    TokenType::To
                } else {
                    TokenType::Sub
                }
            }
            '*' => {
                if self.match_char('=') {
                    TokenType::SetMul
                } else {
                    TokenType::Star
                }
            }
            '/' => {
                if self.match_char('/') {
                    while self.is_non_empty() {
                        // Comment ends at new line
                        if self.advance().unwrap() == '\n' {
                            break;
                        }
                    }
                    self.skip_space();
                    return self.scan_token();
                } else if self.match_char('=') {
                    TokenType::SetDiv
                } else {
                    TokenType::Div
                }
            }
            '%' => TokenType::Mod,
            '&' => {
                if self.match_char('&') {
                    TokenType::And
                } else {
                    TokenType::Ref
                }
            }
            '|' => {
                if self.match_char('|') {
                    TokenType::Or
                } else {
                    TokenType::Vbar
                }
            }
            '=' => {
                if self.match_char('=') {
                    TokenType::Eq
                } else {
                    TokenType::Set
                }
            }
            '!' => {
                if self.match_char('=') {
                    TokenType::Neq
                } else {
                    TokenType::Not
                }
            }
            '>' => {
                if self.match_char('=') {
                    TokenType::Geq
                } else {
                    TokenType::Gre
                }
            }
            '<' => {
                if self.match_char('=') {
                    TokenType::Leq
                } else {
                    TokenType::Low
                }
            }
            '"' => self.string()?,
            _ => {
                if Lexer::is_digit(c) {
                    self.number()
                } else if Lexer::is_alpha(c) {
                    self.identifier()
                } else {
                    return error(diagnostic(
                        format!("unexpected character '{}'", c),
                        self.source(),
                    ));
                }
            }
        };
        let source = self.source();
        Ok(Token::new(token_type, source))
    }

    fn identifier(&mut self) -> TokenType {
        while self.is_non_empty() && Lexer::is_alpha_numeric(*self.peek().unwrap()) {
            self.advance();
        }

        let text = self.view();
        match text {
            "import" => TokenType::Import,
            "struct" => TokenType::Struct,
            "io" => TokenType::Io,
            "in" => TokenType::In,
            "fn" => TokenType::Function,
            "const" => TokenType::Const,
            "extern" => TokenType::Extern,
            "let" => TokenType::Let,
            "if" => TokenType::If,
            "else" => TokenType::Else,
            "for" => TokenType::For,
            "while" => TokenType::While,
            "return" => TokenType::Return,
            "break" => TokenType::Break,
            "self" => TokenType::VSelf,
            "true" => TokenType::Bool(true),
            "false" => TokenType::Bool(false),
            _ => TokenType::Identifier(text.into()),
        }
    }

    fn number(&mut self) -> TokenType {
        while self.is_non_empty() {
            let next = *self.peek().unwrap();
            if Lexer::is_digit(next) {
                self.advance();
            } else if next == '.' {
                self.advance();
                return self.float();
            } else {
                break;
            }
        }

        TokenType::Int(self.view().parse().unwrap())
    }

    fn float(&mut self) -> TokenType {
        while self.is_non_empty() {
            let next = self.peek().unwrap();
            if Lexer::is_digit(*next) {
                self.advance();
            } else {
                break;
            }
        }

        TokenType::Float(self.view().parse().unwrap())
    }

    /// Parses a single string.
    fn string(&mut self) -> Result<TokenType> {
        self.start += 1;

        let mut value = String::new();

        while let Some(ch) = self.advance() {
            match ch {
                '"' => return Ok(TokenType::String(value)),

                '\n' => {
                    return error(diagnostic("unclosed string literal", self.source()));
                }

                '\\' => value.push(self.escaped()?),

                ch => value.push(ch),
            }
        }

        error(diagnostic("unclosed string literal", self.source()))
    }

    fn escaped(&mut self) -> Result<char> {
        let escaped = match self.advance() {
            Some(ch) => ch,
            _ => {
                return error(diagnostic("unclosed string literal", self.source()));
            }
        };

        match escaped {
            'n' => Ok('\n'),
            'r' => Ok('\r'),
            't' => Ok('\t'),
            '0' => Ok('\0'),
            '\\' => Ok('\\'),
            '"' => Ok('"'),
            c => {
                while let Some(ch) = self.advance() {
                    if matches!(ch, '"' | '\n') {
                        break;
                    }
                }

                error(diagnostic(
                    format!("unknown escape character '\\{}'", c),
                    self.source(),
                ))
            }
        }
    }

    fn match_char(&mut self, c: char) -> bool {
        match self.peek() {
            Some(p) => *p == c && self.advance().is_some(),
            _ => false,
        }
    }

    fn peek(&mut self) -> Option<&char> {
        self.chars.peek().map(|(_, ch)| ch)
    }

    fn skip_space(&mut self) {
        while let Some(c) = self.peek()
            && matches!(c, ' ' | '\r' | '\t' | '\n')
        {
            self.advance().expect("expected token exists");
        }
    }

    fn is_alpha(c: char) -> bool {
        c.is_ascii_alphabetic() || c == '_'
    }

    fn is_digit(c: char) -> bool {
        c.is_ascii_digit()
    }

    fn is_alpha_numeric(c: char) -> bool {
        Lexer::is_alpha(c) || Lexer::is_digit(c)
    }

    fn is_non_empty(&mut self) -> bool {
        self.chars.peek().is_some()
    }

    fn advance(&mut self) -> Option<char> {
        self.chars.next().map(|(index, ch)| {
            self.end = index;
            ch
        })
    }

    fn view(&self) -> &str {
        &self.source[self.start + 1..self.end + 1]
    }
}

impl<'a> Iterator for Lexer<'a> {
    type Item = Result<Token>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.is_non_empty() {
            Some(self.scan_token())
        } else {
            None
        }
    }
}

impl<'a> Location for Lexer<'a> {
    fn source(&self) -> Source {
        Source::new(self.file_id, self.start + 1..self.end + 1)
    }
}
