//! A small reader for PostgreSQL's node headers, enough for `gen-ast` and
//! `gen-node-text` (milestone **M3**).
//!
//! It only has to understand what `src/backend/nodes/gen_node_support.pl`
//! (vendored) understands: `typedef struct X { NodeTag type; ... } X;`,
//! `typedef enum`, field declarations with `pg_node_attr(...)` annotations,
//! `#define` constants, and comments. Follow that script's parsing rules
//! line for line rather than writing a general C parser.
//!
//! TODO(M3): `parse_headers(paths) -> Vec<Item>` where an item is a struct
//! (name, fields with C type text and attributes), an enum (name, variants
//! with values) or a constant.

/// A parsed header item.
#[derive(Clone, Debug)]
pub enum Item {
    Struct {
        name: String,
        fields: Vec<Field>,
        attrs: Vec<String>,
    },
    Enum {
        name: String,
        variants: Vec<(String, i64)>,
    },
    Const {
        name: String,
        value: String,
    },
}

/// A struct field.
#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub c_type: String,
    pub attrs: Vec<String>,
}

pub fn parse_headers(texts: &[(&str, &str)]) -> Result<Vec<Item>, String> {
    unimplemented!("M3: header reader")
}
