//! SQL/JSON (`json_value_expr` L17058 and the JSON_TABLE, JSON_OBJECT,
//! JSON_ARRAY, IS JSON productions; makefuncs `makeJsonFormat`,
//! `makeJsonValueExpr`, `makeJsonBehavior`, `makeJsonKeyValue`,
//! `makeJsonIsPredicate`, `makeJsonTablePathSpec`) and SQL/XML (`xml_*`,
//! `makeXmlExpr`).
//!
//! `FORMAT JSON` relies on the filter's `FORMAT_LA` rewrite.
//!
//! TODO(M3): port the untranslated actions for these nonterminals.
