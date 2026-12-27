//! A field's value as the generated `get` and `make` hand it over
//! (`generated/pg18/fields.rs`); [`crate::field`] gives `get` to other
//! crates.

use pg_ast::{Ast, Id, ListId, Loc, NodeId, NodeKind, NodeTag, StrId};

/// One field of a node, by its Rust shape. Which `WRITE_*_FIELD` macro
/// writes it is in [`pg_ast::NODES`]; the shape alone decides the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// A `Node *` or `T *` field.
    Node(Option<NodeId>),
    /// A `List *` field.
    List(ListId),
    /// `char *`.
    Str(Option<StrId>),
    Bool(bool),
    /// `char`.
    Char(u8),
    /// An integer of any width, an enum as its C value, or a location.
    /// (gen-node-text refuses `uint64` fields, which raw trees lack.)
    Int(i64),
}

impl Field {
    /// The value of a field `makeNode` leaves alone: zero, `NULL` or `NIL`.
    /// The reader uses it for `read_write_ignore` fields, which
    /// gen_node_support.pl reads as their `read_as` value, zero for every
    /// raw-tree type (L998-L1011).
    pub fn zero(kind: pg_ast::meta::FieldKind) -> Field {
        use pg_ast::meta::FieldKind as K;
        match kind {
            K::Node | K::NodeOf(_) => Field::Node(None),
            K::List => Field::List(ListId::NIL),
            K::Str => Field::Str(None),
            K::Bool => Field::Bool(false),
            K::Char => Field::Char(0),
            K::Loc | K::I16 | K::U16 | K::I32 | K::U32 | K::I64 | K::U64 | K::F64 | K::Enum(_) => {
                Field::Int(0)
            }
        }
    }
}

/// All fields of one node, in `NODES[tag].fields` order, for `make`.
#[derive(Clone, Copy)]
pub(crate) struct Fields<'a>(pub &'a [Field]);

/// Why `make` could not build a node: field `field` does not fit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FieldError {
    pub field: Option<usize>,
    pub message: String,
}

impl FieldError {
    fn at(field: usize, message: String) -> Self {
        FieldError {
            field: Some(field),
            message,
        }
    }

    /// `make` was asked for a type it does not build: one written by hand.
    pub fn no_fields(tag: NodeTag) -> Self {
        FieldError {
            field: None,
            message: format!("{} is not built from fields", tag.meta().label),
        }
    }
}

impl<'a> Fields<'a> {
    fn get(&self, i: usize) -> Result<Field, FieldError> {
        self.0
            .get(i)
            .copied()
            .ok_or_else(|| FieldError::at(i, "missing field".into()))
    }

    fn wrong(i: usize, want: &str, got: Field) -> FieldError {
        FieldError::at(i, format!("expected {want}, found {got:?}"))
    }

    pub fn node(&self, i: usize) -> Result<Option<NodeId>, FieldError> {
        match self.get(i)? {
            Field::Node(n) => Ok(n),
            other => Err(Self::wrong(i, "a node", other)),
        }
    }

    /// A `T *` field: NULL, or a node of type `T`.
    pub fn node_of<T: NodeKind>(&self, ast: &Ast, i: usize) -> Result<Option<Id<T>>, FieldError> {
        let Some(id) = self.node(i)? else {
            return Ok(None);
        };
        ast.cast::<T>(id).map(Some).ok_or_else(|| {
            FieldError::at(
                i,
                format!(
                    "expected {{{}, found {}",
                    T::TAG.meta().label,
                    ast.tag(id).meta().label
                ),
            )
        })
    }

    pub fn list(&self, i: usize) -> Result<ListId, FieldError> {
        match self.get(i)? {
            Field::List(l) => Ok(l),
            other => Err(Self::wrong(i, "a list", other)),
        }
    }

    pub fn str(&self, i: usize) -> Result<Option<StrId>, FieldError> {
        match self.get(i)? {
            Field::Str(s) => Ok(s),
            other => Err(Self::wrong(i, "a string", other)),
        }
    }

    pub fn bool(&self, i: usize) -> Result<bool, FieldError> {
        match self.get(i)? {
            Field::Bool(b) => Ok(b),
            other => Err(Self::wrong(i, "a bool", other)),
        }
    }

    pub fn char(&self, i: usize) -> Result<u8, FieldError> {
        match self.get(i)? {
            Field::Char(c) => Ok(c),
            other => Err(Self::wrong(i, "a char", other)),
        }
    }

    /// An integer field of Rust type `T`, range-checked.
    pub fn int<T: TryFrom<i64>>(&self, i: usize) -> Result<T, FieldError> {
        match self.get(i)? {
            Field::Int(v) => T::try_from(v).map_err(|_| {
                FieldError::at(
                    i,
                    format!("{v} is out of range for {}", std::any::type_name::<T>()),
                )
            }),
            other => Err(Self::wrong(i, "an integer", other)),
        }
    }

    pub fn loc(&self, i: usize) -> Result<Loc, FieldError> {
        self.int(i).map(Loc)
    }

    /// An enum field, from its C value.
    pub fn enumerator<E>(&self, i: usize, from_c: fn(i32) -> Option<E>) -> Result<E, FieldError> {
        let v: i32 = self.int(i)?;
        from_c(v).ok_or_else(|| {
            FieldError::at(
                i,
                format!(
                    "{v} is not a value of {}",
                    std::any::type_name::<E>()
                        .rsplit("::")
                        .next()
                        .unwrap_or("the enum")
                ),
            )
        })
    }
}
