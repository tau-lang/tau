use crate::{ast::Location, lexer::Source};
use std::fmt::{Display, Formatter, Result};
use symbol_table::GlobalSymbol;

#[derive(Debug, Clone, Hash, Eq, PartialEq)]
pub struct Identifier {
    /// A global symbol is a interned string in the global symbol table.
    /// Multiple symbols refer to the same string, which allows us to remove
    /// useless clone calls without introducing live times.
    ///
    /// <https://docs.rs/symbol_table/latest/symbol_table/struct.GlobalSymbol.html>
    name: GlobalSymbol,
    source: Source,
}

impl Identifier {
    pub fn new(name: GlobalSymbol, source: Source) -> Self {
        Identifier { name, source }
    }

    pub fn name(&self) -> &str {
        self.name.as_str()
    }

    pub fn symbol(&self) -> GlobalSymbol {
        self.name
    }
}

impl Location for Identifier {
    fn source(&self) -> Source {
        self.source
    }
}

impl Display for Identifier {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> Result {
        formatter.write_str(self.name())
    }
}

impl From<Identifier> for GlobalSymbol {
    fn from(value: Identifier) -> GlobalSymbol {
        value.name
    }
}

/// Path to a item, non-empty vec of identifiers.
///
/// # Examples
///
/// ```txt
/// module::Struct::member
/// member
/// ```
#[derive(PartialEq, Debug)]
pub struct Path(Vec<PathSegment>);

impl Path {
    pub fn new(first: PathSegment) -> Self {
        Self(vec![first])
    }

    pub fn join(&mut self, seg: PathSegment) {
        self.0.push(seg)
    }

    /// ```txt
    /// module::Struct::member
    /// ~~~~~~~~~~~~~~~~~~~~~~
    /// ```
    pub fn segments(&self) -> &[PathSegment] {
        &self.0
    }

    /// ```txt
    /// module::Struct::member
    /// ~~~~~~~~~~~~~~
    /// ```
    pub fn subspaces(&self) -> &[PathSegment] {
        let n = self.0.len().saturating_sub(1);
        &self.0[..n]
    }

    /// ```txt
    /// module::Struct::member
    ///                 ~~~~~~
    /// ```
    pub fn name(&self) -> &PathSegment {
        self.0.last().unwrap()
    }

    /// Whether or not this path contains at least one subspaces.
    pub fn is_qualified(&self) -> bool {
        self.0.len() > 1
    }

    pub fn mangled(self: &Path) -> GlobalSymbol {
        // https://en.wikipedia.org/wiki/Name_mangling#Complex_example
        let path = self
            .0
            .iter()
            .map(|s| {
                let name = s.symbol().as_str();
                format!("{}{}", name.len(), name)
            })
            .collect::<Vec<_>>()
            .join("");
        GlobalSymbol::from(format!("_TN{}E", path))
    }
}

impl Location for Path {
    fn source(&self) -> Source {
        match self.segments().first() {
            Some(start) => start.source().merge(self.name().source()),
            None => self.name().source(),
        }
    }
}

pub type PathSegment = Identifier;
