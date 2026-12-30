use crate::{
    ast::{Location, TypedAst, Unfold, ast_type::AstType, identifier::Identifier, path::Path},
    error::{Error, Result, diagnostic, error, label},
    lexer::Source,
    type_::{Type, Typed, prelude::*, uid::UniqueIdGenerator},
};
use std::{
    collections::HashMap,
    fmt::Debug,
    sync::{Arc, Mutex},
};
use symbol_table::{GlobalSymbol, static_symbol};

pub mod mangle {
    use super::ModuleInterface;
    use symbol_table::GlobalSymbol;

    pub fn sym(sym: &str) -> String {
        format!("{}{}", sym.len(), sym)
    }

    pub fn concat(module: &ModuleInterface, sym: &str) -> String {
        format!("{}{}", module.mangled, self::sym(sym))
    }

    // https://en.wikipedia.org/wiki/Name_mangling#Complex_example
    pub fn tau(mangled: &str) -> GlobalSymbol {
        GlobalSymbol::from(format!("_TN{}", mangled))
    }

    pub fn demangle(mangled: &str) -> String {
        // How many chars of the identifier are left?
        let mut len = 0;
        let mut state = Option::None;

        mangled
            .chars()
            .skip(3) // prefix _TN
            .filter_map(|c| {
                match &mut state {
                    None => {
                        if let Some(d) = c.to_digit(10) {
                            len *= 10;
                            len += d;
                        } else {
                            let mut buf = String::with_capacity(len as usize);
                            buf.push(c);
                            state = Some(buf);
                            len -= 1;
                        }
                    }
                    Some(buf) => {
                        buf.push(c);
                        len -= 1;
                    }
                }
                if len == 0 { state.take() } else { None }
            })
            .collect::<Vec<_>>()
            .join("::")
    }
}

pub type Scope = HashMap<GlobalSymbol, ItemInterface>;

pub trait Named {
    fn id(&self) -> &Identifier;

    fn name(&self) -> GlobalSymbol {
        self.id().symbol()
    }
}

impl<T: ?Sized + Named> Location for T {
    fn source(&self) -> Source {
        self.id().source()
    }
}

pub trait Item: Debug + Named {
    fn mangled(&self) -> GlobalSymbol;

    fn type_(&self) -> &Typed;
}

pub trait Namespace: Debug + Named {
    fn find_item(&self, name: &Identifier) -> Result<&ItemInterface> {
        self.items()
            .get(&name.symbol())
            .ok_or_else(|| self.not_found(name))
    }

    fn find_subspace(&self, name: &Identifier) -> Result<&ModuleInterface>;

    fn items(&self) -> &Scope;

    fn not_found(&self, name: &Identifier) -> Error {
        let message = if self.items().is_empty() {
            format!("item not found, {} is empty", self.name())
        } else {
            let exists = self
                .items()
                .keys()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            format!("item not found, but the following exists: {}", exists)
        };

        Error::new(diagnostic(message, name))
    }
}

#[derive(Debug)]
pub struct ItemInterface {
    name: Identifier,

    mangled: GlobalSymbol,

    type_: Typed,
}

impl ItemInterface {
    pub fn new(name: Identifier, mangled: GlobalSymbol, type_: Typed) -> Self {
        Self {
            name,
            mangled,
            type_,
        }
    }
}

impl Named for ItemInterface {
    fn id(&self) -> &Identifier {
        &self.name
    }
}

impl Item for ItemInterface {
    fn mangled(&self) -> GlobalSymbol {
        self.mangled
    }

    fn type_(&self) -> &Typed {
        &self.type_
    }
}

#[derive(Debug)]
pub struct StructInterface {
    /// The name of this struct.
    name: Identifier,

    /// Attributes
    items: Scope,
}

impl StructInterface {
    pub fn new(name: Identifier) -> Self {
        Self {
            name,
            items: Scope::new(),
        }
    }

    pub fn declare_item(&mut self, item: ItemInterface) -> Result<()> {
        let definition = item.source();
        self.items.insert(item.name(), item).map_or(Ok(()), |def| {
            error(
                diagnostic("field already exists", definition)
                    .with_label(label("variable was already declared here", def.source())),
            )
        })
    }
}

impl Named for StructInterface {
    fn id(&self) -> &Identifier {
        &self.name
    }
}

impl Namespace for StructInterface {
    fn items(&self) -> &Scope {
        &self.items
    }

    fn find_subspace(&self, name: &Identifier) -> Result<&ModuleInterface> {
        error(
            diagnostic("structs can not contain namespaces", name).with_label(label(
                format!("when trying to access struct {}", self.name),
                self,
            )),
        )
    }
}

#[derive(Debug)]
pub struct ModuleInterface {
    /// The name of this module.
    name: Identifier,

    mangled: String,

    /// Available submodules.
    subspaces: HashMap<GlobalSymbol, Arc<ModuleInterface>>,

    /// Associated types, functions and variables.
    items: Scope,

    ast: Mutex<Option<TypedAst>>,
}

impl ModuleInterface {
    pub fn new(name: Identifier, mangled: String) -> Self {
        Self {
            name,
            mangled,
            subspaces: HashMap::new(),
            items: Scope::new(),
            ast: Mutex::new(None),
        }
    }

    pub(crate) fn declare_subspace(&mut self, module: Arc<ModuleInterface>) -> Result<()> {
        self.subspaces
            .insert(module.as_ref().name(), module)
            .map_or(Ok(()), |d| {
                error(diagnostic("struct already exists", d.source()))
            })
    }

    pub(crate) fn declare_item(&mut self, item: ItemInterface) -> Result<()> {
        let definition = item.source();
        self.items.insert(item.name(), item).map_or(Ok(()), |def| {
            error(
                diagnostic("name already exists", definition)
                    .with_label(label("name was already declared here", def.source())),
            )
        })
    }

    pub fn ast(&self) -> &Mutex<Option<TypedAst>> {
        &self.ast
    }
}

impl Named for ModuleInterface {
    fn id(&self) -> &Identifier {
        &self.name
    }
}

impl Namespace for ModuleInterface {
    fn items(&self) -> &Scope {
        &self.items
    }

    fn find_subspace(&self, name: &Identifier) -> Result<&ModuleInterface> {
        if let Some(module) = self.subspaces.get(&name.symbol()) {
            return Ok(module.as_ref());
        }

        let message = if self.items().is_empty() {
            format!("module not found, {} is empty", self.name())
        } else {
            let exists = self
                .subspaces
                .keys()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            format!("module not found, but the following exists: {}", exists)
        };

        error(diagnostic(message, name))
    }
}

#[derive(Debug)]
pub struct Environment {
    ids: UniqueIdGenerator,

    /// The module of the current file.
    pub(crate) module: Arc<ModuleInterface>,

    /// Values defined in the current function
    scopes: Vec<Scope>,

    /// Return type of the current function
    return_type: Typed,
}

impl Environment {
    pub fn new(ids: UniqueIdGenerator, module: Arc<ModuleInterface>) -> Self {
        Self {
            ids,
            module,
            scopes: Vec::new(),
            return_type: void(),
        }
    }

    pub(crate) fn begin_scope(&mut self, scope: Scope) {
        self.scopes.push(scope);
    }

    pub(crate) fn end_scope(&mut self) {
        self.scopes
            .pop()
            .expect("same number of open scopes as closed scopes");
    }

    fn scope_mut(&mut self) -> &mut Scope {
        self.scopes.last_mut().expect("scope exists")
    }

    pub(crate) fn module(&self) -> &ModuleInterface {
        &self.module
    }

    pub(crate) fn module_mut(&mut self) -> &mut ModuleInterface {
        Arc::<ModuleInterface>::get_mut(&mut self.module).expect("No shared value")
    }

    pub(crate) fn declare_var(&mut self, name: Identifier, type_: Typed) -> Result<()> {
        let definition = name.source();
        let mangled = name.symbol();
        self.scope_mut()
            .insert(name.symbol(), ItemInterface::new(name, mangled, type_))
            .map_or(Ok(()), |def| {
                error(
                    diagnostic("variable already exists", definition)
                        .with_label(label("variable was already declared here", def.source())),
                )
            })
    }

    pub fn find_item(&self, path: &Path) -> Result<&ItemInterface> {
        if path.is_qualified() {
            let mut space = self.module() as &ModuleInterface;
            for name in path.subspaces() {
                space = space.find_subspace(name)?;
            }
            space.find_item(path.name())
        } else {
            self.module().find_item(path.name())
        }
    }

    pub(crate) fn find_type(&self, ast_type: &AstType) -> Result<Typed> {
        match ast_type {
            AstType::Primitive(primitive) => Ok(Typed::new(Type::Primitive(*primitive))),
            AstType::Named { name } => Ok(self.find_item(name)?.type_().clone()),
            AstType::Fn { arguments, return_ } => {
                let arguments = arguments
                    .iter()
                    .map(|a| self.find_type(a))
                    .collect::<Result<Vec<Typed>>>()?;
                let return_ = self.find_type(return_.as_ref())?;
                Ok(Typed::new(Type::Fn { arguments, return_ }))
            }
            AstType::Array { type_, size } => {
                let type_ = self.find_type(type_.as_ref())?;
                Ok(Typed::new(Type::Array { type_, size: *size }))
            }
            AstType::Ptr { type_ } => {
                let type_ = self.find_type(type_.as_ref())?;
                Ok(Typed::new(Type::Ptr {
                    type_,
                    unchecked: true,
                }))
            }
        }
    }

    pub(crate) fn find_var(&self, path: &Path) -> Result<&ItemInterface> {
        if path.is_qualified() {
            let mut space = self.module() as &ModuleInterface;
            for name in path.subspaces() {
                space = space.find_subspace(name)?;
            }
            space.find_item(path.name())
        } else {
            for scope in self.scopes.iter().rev() {
                if let Some(value) = scope.get(&path.name().symbol()) {
                    return Ok(value);
                }
            }

            self.module().find_item(path.name())
        }
    }

    pub fn new_unbound_var(&mut self) -> Typed {
        unbound_var(self.ids.next())
    }

    pub fn return_type(&self) -> &Typed {
        &self.return_type
    }

    pub fn set_return_type(&mut self, type_: Typed) {
        self.return_type = type_;
    }

    pub fn main_func(&self) -> Option<GlobalSymbol> {
        self.module()
            .items
            .get(&static_symbol!("main"))
            .map(|main| main.mangled())
    }
}

impl Unfold for Environment {
    type Unfolded = Arc<ModuleInterface>;

    fn unfold(self) -> Self::Unfolded {
        self.module
    }
}
