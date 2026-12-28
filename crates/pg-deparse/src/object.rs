//! The statements on an object of any type: DROP, COMMENT ON, SECURITY
//! LABEL, ALTER EXTENSION's ADD and DROP, and ALTER's RENAME, SET SCHEMA,
//! OWNER TO and DEPENDS ON EXTENSION.
//!
//! Each names its object as gram.y names an object of its type
//! (`ObjectType`): by a dotted name, a name, a type, a signature
//! (`ObjectWithArgs`), or a `List` that puts several together, as `name
//! ON table` does. [`Form`] says which, [`kind`] gives each type's words
//! and form, and [`object`] prints the node. The ALTER statements name a
//! type or a domain by `any_name` where the others take a `Typename`
//! ([`alter_kind`]), and a relation by its `RangeVar`.
//!
//! ```text
//!   COMMENT ON TRIGGER  trg ON s.t  IS 'x'     List [s, t, trg]: the table's
//!              ^words   ^object (OnTable)       names, then the trigger's
//!   DROP OPERATOR CLASS c USING btree           List [btree, c]: the method
//!                       ^object (Using)          first (lcons)
//! ```

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::walk;
use pg_ast::{
    AlterExtensionContentsStmt, AlterObjectDependsStmt, AlterObjectSchemaStmt, AlterOwnerStmt,
    CommentStmt, DropStmt, FunctionParameterMode as Mode, NodeTag, ObjectType, ObjectWithArgs,
    RangeVar, RenameStmt, SecLabelStmt,
};

use crate::expr;
use crate::machine::{Printer, R, Role, invalid};
use crate::out::{Class, Punct, is_operator};
use crate::parts::{
    self, any_name_type, built, drop_behavior, if_exists, raw, relation_expr, typename,
};
use crate::prec::Ex;
use crate::select::{self, PERMANENT};

/// How a statement names an object of a type, and the node it builds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Form {
    /// `any_name` and its `attrs` (gram.y L7104-L7112): a `List` of
    /// `String`s, `a.b.c`.
    AnyName,
    /// `name` (L17327): a `String`.
    Name,
    /// `Typename` (L14459-L14493): a `TypeName`.
    Typename,
    /// `aggregate_with_argtypes` (L8695-L8705): an `ObjectWithArgs`.
    Aggregate,
    /// `function_with_argtypes` (L8440-L8480): an `ObjectWithArgs`.
    Function,
    /// `operator_with_argtypes` (L9125-L9134): an `ObjectWithArgs`.
    Operator,
    /// `name ON any_name`: a `List` of the table's names, then the
    /// object's (`lappend`).
    OnTable,
    /// `name ON DOMAIN any_name`: a `List` of the domain, a `TypeName`
    /// that `makeTypeNameFromNameList` built, and the constraint's name.
    DomainConstraint,
    /// `FOR Typename LANGUAGE name`: a `List` of the `TypeName` and the
    /// language's name.
    Transform,
    /// `any_name USING name`: a `List` of the access method's name, then
    /// the object's (`lcons`).
    Using,
    /// `NumericOnly` (L5075-L5086): an `Integer` or a `Float`.
    LargeObject,
    /// `(Typename AS Typename)`: a `List` of two `TypeName`s.
    Cast,
}

/// The words that name an object type, and how its object is named, as
/// COMMENT ON names them (gram.y L7150-L7318), which takes every type
/// that a statement of this module takes by its object.
fn kind(t: ObjectType) -> Option<(&'static str, Form)> {
    use ObjectType as O;
    Some(match t {
        O::ObjectAccessMethod => ("ACCESS METHOD", Form::Name),
        O::ObjectAggregate => ("AGGREGATE", Form::Aggregate),
        O::ObjectCast => ("CAST", Form::Cast),
        O::ObjectColumn => ("COLUMN", Form::AnyName),
        O::ObjectCollation => ("COLLATION", Form::AnyName),
        O::ObjectConversion => ("CONVERSION", Form::AnyName),
        O::ObjectDatabase => ("DATABASE", Form::Name),
        O::ObjectDomain => ("DOMAIN", Form::Typename),
        O::ObjectDomconstraint => ("CONSTRAINT", Form::DomainConstraint),
        O::ObjectEventTrigger => ("EVENT TRIGGER", Form::Name),
        O::ObjectExtension => ("EXTENSION", Form::Name),
        O::ObjectFdw => ("FOREIGN DATA WRAPPER", Form::Name),
        O::ObjectForeignServer => ("SERVER", Form::Name),
        O::ObjectForeignTable => ("FOREIGN TABLE", Form::AnyName),
        O::ObjectFunction => ("FUNCTION", Form::Function),
        O::ObjectIndex => ("INDEX", Form::AnyName),
        // `opt_procedural LANGUAGE` (L5161-L5164): PROCEDURAL is noise.
        O::ObjectLanguage => ("LANGUAGE", Form::Name),
        O::ObjectLargeobject => ("LARGE OBJECT", Form::LargeObject),
        O::ObjectMatview => ("MATERIALIZED VIEW", Form::AnyName),
        O::ObjectOpclass => ("OPERATOR CLASS", Form::Using),
        O::ObjectOperator => ("OPERATOR", Form::Operator),
        O::ObjectOpfamily => ("OPERATOR FAMILY", Form::Using),
        O::ObjectPolicy => ("POLICY", Form::OnTable),
        O::ObjectProcedure => ("PROCEDURE", Form::Function),
        O::ObjectPublication => ("PUBLICATION", Form::Name),
        O::ObjectRole => ("ROLE", Form::Name),
        O::ObjectRoutine => ("ROUTINE", Form::Function),
        O::ObjectRule => ("RULE", Form::OnTable),
        O::ObjectSchema => ("SCHEMA", Form::Name),
        O::ObjectSequence => ("SEQUENCE", Form::AnyName),
        O::ObjectSubscription => ("SUBSCRIPTION", Form::Name),
        O::ObjectStatisticExt => ("STATISTICS", Form::AnyName),
        O::ObjectTabconstraint => ("CONSTRAINT", Form::OnTable),
        O::ObjectTable => ("TABLE", Form::AnyName),
        O::ObjectTablespace => ("TABLESPACE", Form::Name),
        O::ObjectTransform => ("TRANSFORM", Form::Transform),
        O::ObjectTrigger => ("TRIGGER", Form::OnTable),
        O::ObjectTsconfiguration => ("TEXT SEARCH CONFIGURATION", Form::AnyName),
        O::ObjectTsdictionary => ("TEXT SEARCH DICTIONARY", Form::AnyName),
        O::ObjectTsparser => ("TEXT SEARCH PARSER", Form::AnyName),
        O::ObjectTstemplate => ("TEXT SEARCH TEMPLATE", Form::AnyName),
        O::ObjectType => ("TYPE", Form::Typename),
        O::ObjectView => ("VIEW", Form::AnyName),
        _ => return None,
    })
}

/// As [`kind`], for the ALTER statements, which name a domain or a type
/// by `any_name` (`ALTER DOMAIN_P any_name`, `ALTER TYPE_P any_name`).
fn alter_kind(t: ObjectType) -> Option<(&'static str, Form)> {
    match t {
        ObjectType::ObjectDomain => Some(("DOMAIN", Form::AnyName)),
        ObjectType::ObjectType => Some(("TYPE", Form::AnyName)),
        _ => kind(t),
    }
}

/// `object_type_any_name` (gram.y L7051-L7065).
fn object_type_any_name(t: ObjectType) -> bool {
    use ObjectType as O;
    matches!(
        t,
        O::ObjectTable
            | O::ObjectSequence
            | O::ObjectView
            | O::ObjectMatview
            | O::ObjectIndex
            | O::ObjectForeignTable
            | O::ObjectCollation
            | O::ObjectConversion
            | O::ObjectStatisticExt
            | O::ObjectTsparser
            | O::ObjectTsdictionary
            | O::ObjectTstemplate
            | O::ObjectTsconfiguration
    )
}

/// `drop_type_name` (gram.y L7081-L7090).
fn drop_type_name(t: ObjectType) -> bool {
    use ObjectType as O;
    matches!(
        t,
        O::ObjectAccessMethod
            | O::ObjectEventTrigger
            | O::ObjectExtension
            | O::ObjectFdw
            | O::ObjectLanguage
            | O::ObjectPublication
            | O::ObjectSchema
            | O::ObjectForeignServer
    )
}

/// `object_type_name` (gram.y L7073-L7079).
fn object_type_name(t: ObjectType) -> bool {
    use ObjectType as O;
    drop_type_name(t)
        || matches!(
            t,
            O::ObjectDatabase | O::ObjectRole | O::ObjectSubscription | O::ObjectTablespace
        )
}

/// The types that take a signature: an aggregate's, or a function's.
fn signed(t: ObjectType) -> bool {
    use ObjectType as O;
    matches!(
        t,
        O::ObjectAggregate | O::ObjectFunction | O::ObjectProcedure | O::ObjectRoutine
    )
}

/// The types that DROP takes: `DropStmt`'s own rules (gram.y
/// L6916-L7048) and those of L6826-L6874, L8976-L9093, L9220-L9235 and
/// L9276-L9286.
fn dropped(t: ObjectType) -> bool {
    use ObjectType as O;
    object_type_any_name(t)
        || drop_type_name(t)
        || signed(t)
        || matches!(
            t,
            O::ObjectPolicy
                | O::ObjectRule
                | O::ObjectTrigger
                | O::ObjectType
                | O::ObjectDomain
                | O::ObjectOperator
                | O::ObjectCast
                | O::ObjectOpclass
                | O::ObjectOpfamily
                | O::ObjectTransform
        )
}

/// The types that SECURITY LABEL takes (gram.y L7335-L7446).
fn labeled(t: ObjectType) -> bool {
    use ObjectType as O;
    object_type_any_name(t)
        || object_type_name(t)
        || signed(t)
        || matches!(
            t,
            O::ObjectColumn | O::ObjectType | O::ObjectDomain | O::ObjectLargeobject
        )
}

/// The types that ALTER EXTENSION adds and drops (gram.y L5310-L5441).
fn extension_member(t: ObjectType) -> bool {
    use ObjectType as O;
    object_type_any_name(t)
        || object_type_name(t)
        || signed(t)
        || matches!(
            t,
            O::ObjectCast
                | O::ObjectDomain
                | O::ObjectOperator
                | O::ObjectOpclass
                | O::ObjectOpfamily
                | O::ObjectTransform
                | O::ObjectType
        )
}

/// The types that RENAME names by their object (gram.y L9386-L9972).
fn renamed(t: ObjectType) -> bool {
    use ObjectType as O;
    signed(t)
        || matches!(
            t,
            O::ObjectCollation
                | O::ObjectConversion
                | O::ObjectDomain
                | O::ObjectFdw
                | O::ObjectLanguage
                | O::ObjectOpclass
                | O::ObjectOpfamily
                | O::ObjectPublication
                | O::ObjectForeignServer
                | O::ObjectSubscription
                | O::ObjectEventTrigger
                | O::ObjectStatisticExt
                | O::ObjectTsparser
                | O::ObjectTsdictionary
                | O::ObjectTstemplate
                | O::ObjectTsconfiguration
                | O::ObjectType
        )
}

/// The types that SET SCHEMA names by their object (gram.y
/// L10062-L10333).
fn moved(t: ObjectType) -> bool {
    use ObjectType as O;
    signed(t)
        || matches!(
            t,
            O::ObjectCollation
                | O::ObjectConversion
                | O::ObjectDomain
                | O::ObjectExtension
                | O::ObjectOperator
                | O::ObjectOpclass
                | O::ObjectOpfamily
                | O::ObjectStatisticExt
                | O::ObjectTsparser
                | O::ObjectTsdictionary
                | O::ObjectTstemplate
                | O::ObjectTsconfiguration
                | O::ObjectType
        )
}

/// The types that OWNER TO takes (gram.y L10398-L10614).
fn owned(t: ObjectType) -> bool {
    use ObjectType as O;
    signed(t)
        || matches!(
            t,
            O::ObjectCollation
                | O::ObjectConversion
                | O::ObjectDatabase
                | O::ObjectDomain
                | O::ObjectLanguage
                | O::ObjectLargeobject
                | O::ObjectOperator
                | O::ObjectOpclass
                | O::ObjectOpfamily
                | O::ObjectSchema
                | O::ObjectType
                | O::ObjectTablespace
                | O::ObjectStatisticExt
                | O::ObjectTsdictionary
                | O::ObjectTsconfiguration
                | O::ObjectFdw
                | O::ObjectForeignServer
                | O::ObjectEventTrigger
                | O::ObjectPublication
                | O::ObjectSubscription
        )
}

/// The relations that ALTER names by a `RangeVar`, and whether by
/// `relation_expr` (`true`, which takes `ONLY`) or by `qualified_name`.
fn relation_kind(t: ObjectType) -> Option<(&'static str, bool)> {
    use ObjectType as O;
    Some(match t {
        O::ObjectTable => ("TABLE", true),
        O::ObjectForeignTable => ("FOREIGN TABLE", true),
        O::ObjectSequence => ("SEQUENCE", false),
        O::ObjectView => ("VIEW", false),
        O::ObjectMatview => ("MATERIALIZED VIEW", false),
        O::ObjectIndex => ("INDEX", false),
        _ => return None,
    })
}

/// A relation that ALTER names: `relation_expr` and
/// `extended_relation_expr` (gram.y L13922-L13958) when `any`, else
/// `qualified_name` (L17309-L17318), whose `makeRangeVar` sets `inh`
/// (makefuncs.c L473-L486), so never `ONLY`.
fn relation_name<'a>(
    p: &mut Printer<'a>,
    rel: Option<View<'a, RangeVar>>,
    any: bool,
    tag: NodeTag,
) -> R {
    let rel = rel.ok_or_else(|| invalid(Some(tag), "an ALTER without its relation"))?;
    if !any && !rel.inh() {
        return Err(invalid(
            Some(tag),
            "ONLY where gram.y takes a qualified_name",
        ));
    }
    relation_expr(p, rel)
}

/// A `List` node's elements.
fn items<'a>(node: NodeRef<'a>, tag: NodeTag) -> Result<ListRef<'a>, crate::DeparseError> {
    match node {
        NodeRef::List(l) => Ok(l.items()),
        _ => Err(invalid(Some(tag), "an object's names that are not a List")),
    }
}

/// The names `from..to` of `names` as `any_name` and its `attrs` (gram.y
/// L7104-L7112) name them: a `ColId`, then `attr_name`s.
fn any_name<'a>(
    p: &mut Printer<'a>,
    names: ListRef<'a>,
    from: usize,
    to: usize,
    tag: NodeTag,
) -> R {
    if from >= to {
        return Err(invalid(Some(tag), "an empty name"));
    }
    for (i, n) in names.iter().enumerate().take(to).skip(from) {
        if i > from {
            p.p(Punct::Dot);
        }
        let Some(NodeRef::String(s)) = n else {
            return Err(invalid(
                Some(tag),
                "a name list holds a node that is not a String",
            ));
        };
        p.name(
            s.sval(),
            if i == from {
                Class::ColId
            } else {
                Class::ColLabel
            },
        )?;
    }
    Ok(())
}

/// The `String` at `i` of `names`, as a `name` (gram.y L17327).
fn name_at<'a>(p: &mut Printer<'a>, names: ListRef<'a>, i: usize, tag: NodeTag) -> R {
    match names.get(i) {
        Some(Some(NodeRef::String(s))) => p.name(s.sval(), Class::ColId),
        _ => Err(invalid(Some(tag), "an object's name that is not a String")),
    }
}

/// The two elements of a `List` that `list_make2` built.
fn pair<'a>(
    node: NodeRef<'a>,
    tag: NodeTag,
) -> Result<(NodeRef<'a>, NodeRef<'a>), crate::DeparseError> {
    let l = items(node, tag)?;
    match (l.len(), l.get(0), l.get(1)) {
        (2, Some(Some(a)), Some(Some(b))) => Ok((a, b)),
        _ => Err(invalid(
            Some(tag),
            "an object's list that is not the two nodes its rule builds",
        )),
    }
}

/// The object `node`, named in the form `form`.
fn object<'a>(p: &mut Printer<'a>, form: Form, node: Option<NodeRef<'a>>, tag: NodeTag) -> R {
    let node = node.ok_or_else(|| invalid(Some(tag), "a statement on no object"))?;
    match (form, node) {
        (Form::AnyName, _) => {
            let names = items(node, tag)?;
            any_name(p, names, 0, names.len(), tag)
        }
        (Form::Name, NodeRef::String(s)) => p.name(s.sval(), Class::ColId),
        (Form::Typename, NodeRef::TypeName(t)) => typename(p, t),
        (Form::Aggregate | Form::Function | Form::Operator, NodeRef::ObjectWithArgs(o)) => {
            with_args(p, form, o)
        }
        (Form::OnTable, _) => {
            let names = items(node, tag)?;
            let last = names.len().saturating_sub(1);
            name_at(p, names, last, tag)?;
            p.kw("ON");
            any_name(p, names, 0, last, tag)
        }
        (Form::DomainConstraint, _) => match pair(node, tag)? {
            (NodeRef::TypeName(t), NodeRef::String(s)) => {
                p.name(s.sval(), Class::ColId)?;
                p.kw("ON DOMAIN");
                any_name_type(p, t)
            }
            _ => Err(invalid(
                Some(tag),
                "a domain's constraint that is not a type and a name",
            )),
        },
        (Form::Transform, _) => match pair(node, tag)? {
            (NodeRef::TypeName(t), NodeRef::String(s)) => {
                p.kw("FOR");
                typename(p, t)?;
                p.kw("LANGUAGE");
                p.name(s.sval(), Class::ColId)
            }
            _ => Err(invalid(
                Some(tag),
                "a transform that is not a type and a language",
            )),
        },
        (Form::Using, _) => {
            let names = items(node, tag)?;
            any_name(p, names, 1, names.len(), tag)?;
            p.kw("USING");
            name_at(p, names, 0, tag)
        }
        (Form::LargeObject, _) => parts::numeric_only(p, node),
        (Form::Cast, _) => match pair(node, tag)? {
            (NodeRef::TypeName(source), NodeRef::TypeName(target)) => {
                p.p(Punct::Open);
                typename(p, source)?;
                p.kw("AS");
                typename(p, target)?;
                p.p(Punct::Close);
                Ok(())
            }
            _ => Err(invalid(Some(tag), "a cast that is not two types")),
        },
        _ => Err(invalid(
            Some(tag),
            "an object whose node its type's rule does not build",
        )),
    }
}

/// A signature (`ObjectWithArgs`) as `form` names it: a function's or a
/// procedure's (`function_with_argtypes`, gram.y L8440-L8480), an
/// aggregate's (`aggregate_with_argtypes`, L8695-L8705) or an
/// operator's (`operator_with_argtypes`, L9125-L9134).
fn with_args<'a>(p: &mut Printer<'a>, form: Form, o: View<'a, ObjectWithArgs>) -> R {
    let tag = NodeTag::ObjectWithArgs;
    let names = o.objname();
    let params = o.objfuncargs();
    if form == Form::Operator {
        if o.args_unspecified() || !params.is_empty() {
            return Err(invalid(
                Some(tag),
                "an operator with a function's parameters",
            ));
        }
        any_operator(p, names, tag)?;
        return oper_argtypes(p, o.objargs(), tag);
    }
    if o.args_unspecified() {
        // A function's name alone: `type_func_name_keyword`, `ColId` or
        // `ColId indirection` (L8455-L8479), which an aggregate's rule
        // does not take.
        if form != Form::Function || !params.is_empty() || !o.objargs().is_empty() {
            return Err(invalid(
                Some(tag),
                "a name without parameters that has some, or of an aggregate",
            ));
        }
        return match (names.len(), names.first()) {
            (1, Some(Some(NodeRef::String(s)))) => p.name(s.sval(), Class::NonReserved),
            _ => p.dotted(names, Class::ColId, tag),
        };
    }
    if !arg_types(p, o) {
        return Err(invalid(
            Some(tag),
            "argument types that are not those of the parameters' input",
        ));
    }
    expr::func_name(p, names, tag)?;
    p.p(Punct::Call);
    let param = if form == Form::Aggregate {
        Param::Aggregate
    } else {
        Param::Signature
    };
    if param == Param::Aggregate && params.is_empty() {
        // `'(' '*' ')'` (L8671-L8674) gives no parameters, and every
        // other `aggr_args` an `aggr_args_list`, which has one at least
        // (L8675-L8693).
        p.p(Punct::Star);
    }
    for (i, node) in params.iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        func_arg(p, node, param)?;
    }
    p.p(Punct::Close);
    Ok(())
}

/// A function's or a procedure's signature (`function_with_argtypes`,
/// gram.y L8440-L8480), as ALTER FUNCTION, CREATE CAST and CREATE
/// TRANSFORM name a function.
pub(crate) fn function_with_argtypes<'a>(p: &mut Printer<'a>, o: View<'a, ObjectWithArgs>) -> R {
    with_args(p, Form::Function, o)
}

/// An operator's signature (`operator_with_argtypes`, gram.y
/// L9125-L9134), as ALTER OPERATOR names an operator.
pub(crate) fn operator_with_argtypes<'a>(p: &mut Printer<'a>, o: View<'a, ObjectWithArgs>) -> R {
    with_args(p, Form::Operator, o)
}

/// `extractArgTypes` (gram.y L18948-L18968): `objargs` holds the type of
/// each parameter but the OUT and TABLE ones. The parse shares the
/// nodes; a tree read back from text has equal ones.
fn arg_types(p: &Printer<'_>, o: View<'_, ObjectWithArgs>) -> bool {
    let mut args = o.objargs().iter();
    for param in o.objfuncargs().iter() {
        let Some(NodeRef::FunctionParameter(f)) = param else {
            return false;
        };
        if matches!(f.mode(), Mode::FuncParamOut | Mode::FuncParamTable) {
            continue;
        }
        let (Some(Some(arg)), Some(t)) = (args.next(), f.arg_type()) else {
            return false;
        };
        let t = t.id().node();
        if arg.id() != t && !walk::equal_except_locations(p.ast, arg.id(), p.ast, t) {
            return false;
        }
    }
    args.next().is_none()
}

/// Where a parameter stands, which decides the modes it takes and
/// whether it takes a default.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Param {
    /// In a signature: `func_arg` (gram.y L8507-L8563).
    Signature,
    /// In an aggregate's signature, in IN, VARIADIC or no mode
    /// (`aggr_arg`, L8629-L8640).
    Aggregate,
    /// In CREATE FUNCTION's list, with a default or without
    /// (`func_arg_with_default`, L8611-L8626).
    Definition,
}

/// A parameter: `[mode] [name] type` (`func_arg`, gram.y L8507-L8563,
/// which writes the mode before the name or after it), then, where
/// `param` takes one, `DEFAULT expr`, whose other spelling is `= expr`.
pub(crate) fn func_arg<'a>(p: &mut Printer<'a>, node: Option<NodeRef<'a>>, param: Param) -> R {
    let tag = NodeTag::FunctionParameter;
    let Some(NodeRef::FunctionParameter(f)) = node else {
        return Err(invalid(
            Some(tag),
            "a parameter that is not a FunctionParameter",
        ));
    };
    let aggregate = param == Param::Aggregate;
    // `arg_class` (L8566-L8571): `IN OUT` is INOUT's other spelling.
    let mode = match f.mode() {
        Mode::FuncParamDefault => None,
        Mode::FuncParamIn => Some("IN"),
        Mode::FuncParamVariadic => Some("VARIADIC"),
        Mode::FuncParamOut if !aggregate => Some("OUT"),
        Mode::FuncParamInout if !aggregate => Some("INOUT"),
        _ => {
            return Err(invalid(
                Some(tag),
                "a parameter's mode that its rule does not give",
            ));
        }
    };
    if f.defexpr().is_some() && param != Param::Definition {
        return Err(invalid(Some(tag), "a default where the rule takes none"));
    }
    if let Some(mode) = mode {
        p.kw(mode);
    }
    if let Some(name) = f.name() {
        // `param_name` (L8576-L8577) is a `type_function_name`.
        p.name(name, Class::TypeFunc)?;
    }
    // `func_type` (L8595-L8609): a `Typename`, or `name.name%TYPE`.
    let t = f
        .arg_type()
        .ok_or_else(|| invalid(Some(tag), "a parameter without a type"))?;
    p.node(NodeRef::TypeName(t), Role::Type);
    if let Some(default) = f.defexpr() {
        p.kw("DEFAULT");
        p.node(default, Role::Expr(Ex::TOP));
    }
    Ok(())
}

/// `any_operator` (gram.y L9112-L9117): the operator, or `ColId.` and
/// another, bare: `OPERATOR(...)` is no `any_operator`.
pub(crate) fn any_operator<'a>(p: &mut Printer<'a>, names: ListRef<'a>, tag: NodeTag) -> R {
    let last = names
        .len()
        .checked_sub(1)
        .ok_or_else(|| invalid(Some(tag), "an empty operator name"))?;
    for (i, n) in names.iter().enumerate() {
        let Some(NodeRef::String(s)) = n else {
            return Err(invalid(
                Some(tag),
                "an operator name that is not a list of names",
            ));
        };
        if i < last {
            p.name(s.sval(), Class::ColId)?;
            p.p(Punct::Dot);
        } else if is_operator(s.sval()) {
            p.op(s.sval());
        } else {
            return Err(invalid(
                Some(tag),
                "an operator name that the scanner does not read back as one",
            ));
        }
    }
    Ok(())
}

/// `oper_argtypes` (gram.y L9095-L9110): two types, or NONE for the one
/// that a prefix operator does not take: a NULL, which only one of them
/// may be.
fn oper_argtypes<'a>(p: &mut Printer<'a>, args: ListRef<'a>, tag: NodeTag) -> R {
    if args.len() != 2 || args.iter().all(|a| a.is_none()) {
        return Err(invalid(
            Some(tag),
            "an operator's arguments that are not two types, or NONE and a type",
        ));
    }
    p.p(Punct::Open);
    for (i, a) in args.iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        match a {
            Some(NodeRef::TypeName(t)) => typename(p, t)?,
            None => p.kw("NONE"),
            Some(other) => {
                return Err(invalid(
                    Some(other.tag()),
                    "an operator's argument that is not a type",
                ));
            }
        }
    }
    p.p(Punct::Close);
    Ok(())
}

/// `comment_text` and `security_label` (gram.y L7320-L7323,
/// L7452-L7454): a string, or NULL.
fn text_or_null<'a>(p: &mut Printer<'a>, text: Option<&'a str>) {
    match text {
        Some(text) => p.string(text),
        None => p.kw("NULL"),
    }
}

/// `RoleId` (gram.y L17461-L17500): a role's name as `RoleSpec` reads it
/// (L17502-L17542), which makes PUBLIC of `public` and refuses `none`, so
/// that no text names a role so named.
fn role_id<'a>(p: &mut Printer<'a>, name: Option<&'a str>, tag: NodeTag) -> R {
    match name {
        Some("public" | "none") => Err(invalid(Some(tag), "a role named public or none")),
        Some(name) => p.name(name, Class::NonReserved),
        None => Err(invalid(Some(tag), "a NULL role name")),
    }
}

/// `DROP` (`DropStmt`, gram.y L6916-L7048, and the rules of
/// L6826-L6874, L8976-L9093, L9220-L9235 and L9276-L9286 that build
/// one): `DROP words [CONCURRENTLY] [IF EXISTS] objects [CASCADE]`.
pub(crate) fn drop_stmt<'a>(p: &mut Printer<'a>, s: View<'a, DropStmt>) -> R {
    let tag = NodeTag::DropStmt;
    let t = s.remove_type();
    let (words, form) = kind(t)
        .filter(|_| dropped(t))
        .ok_or_else(|| invalid(Some(tag), "DROP of an object type that DROP does not take"))?;
    // The lists: `any_name_list`, `name_list`, `type_name_list` and the
    // signatures' (L7099-L7102, L17320-L17324, L7114-L7117, L8434-L8438,
    // L8707-L8711, L9119-L9123); the others drop one object.
    let list = matches!(
        form,
        Form::AnyName
            | Form::Name
            | Form::Typename
            | Form::Function
            | Form::Aggregate
            | Form::Operator
    );
    let objects = s.objects();
    if objects.is_empty() || (!list && objects.len() > 1) {
        return Err(invalid(
            Some(tag),
            "DROP of no object, or of more than its rule takes",
        ));
    }
    if s.concurrent() && t != ObjectType::ObjectIndex {
        return Err(invalid(Some(tag), "CONCURRENTLY of an object but an index"));
    }
    p.kw("DROP");
    p.kw(words);
    if s.concurrent() {
        p.kw("CONCURRENTLY");
    }
    if_exists(p, s.missing_ok());
    for (i, o) in objects.iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        object(p, form, o, tag)?;
    }
    drop_behavior(p, s.behavior());
    Ok(())
}

/// `COMMENT ON words object IS text` (`CommentStmt`, gram.y
/// L7150-L7318).
pub(crate) fn comment_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CommentStmt>) -> R {
    let tag = NodeTag::CommentStmt;
    let (words, form) = kind(s.objtype()).ok_or_else(|| {
        invalid(
            Some(tag),
            "COMMENT on an object type that COMMENT does not take",
        )
    })?;
    p.kw("COMMENT ON");
    p.kw(words);
    object(p, form, s.object(), tag)?;
    p.kw("IS");
    text_or_null(p, s.comment());
    Ok(())
}

/// `SECURITY LABEL [FOR provider] ON words object IS label`
/// (`SecLabelStmt`, gram.y L7335-L7446; `opt_provider` and
/// `security_label`, L7448-L7454).
pub(crate) fn sec_label_stmt<'a>(p: &mut Printer<'a>, s: View<'a, SecLabelStmt>) -> R {
    let tag = NodeTag::SecLabelStmt;
    let t = s.objtype();
    let (words, form) = kind(t).filter(|_| labeled(t)).ok_or_else(|| {
        invalid(
            Some(tag),
            "SECURITY LABEL on an object type that it does not take",
        )
    })?;
    p.kw("SECURITY LABEL");
    if let Some(provider) = s.provider() {
        // `NonReservedWord_or_Sconst` (L1893-L1896): as a string, which
        // the scanner neither truncates nor folds.
        p.kw("FOR");
        p.string(provider);
    }
    p.kw("ON");
    p.kw(words);
    object(p, form, s.object(), tag)?;
    p.kw("IS");
    text_or_null(p, s.label());
    Ok(())
}

/// `ALTER EXTENSION name ADD|DROP words object`
/// (`AlterExtensionContentsStmt`, gram.y L5310-L5441; `add_drop`,
/// L1506-L1508, gives +1 or -1).
pub(crate) fn alter_extension_contents_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, AlterExtensionContentsStmt>,
) -> R {
    let tag = NodeTag::AlterExtensionContentsStmt;
    let t = s.objtype();
    let (words, form) = kind(t).filter(|_| extension_member(t)).ok_or_else(|| {
        invalid(
            Some(tag),
            "ALTER EXTENSION of an object type that it does not take",
        )
    })?;
    let action = match s.action() {
        1 => "ADD",
        -1 => "DROP",
        _ => return Err(invalid(Some(tag), "an action neither ADD nor DROP")),
    };
    p.kw("ALTER EXTENSION");
    p.req_name(s.extname(), tag, Class::ColId)?;
    p.kw(action);
    p.kw(words);
    object(p, form, s.object(), tag)
}

/// `ALTER ... RENAME` (`RenameStmt`, gram.y L9386-L9972; `opt_column`,
/// L9974-L9976, is noise). Every rule sets the type and the new name, and
/// [`built`] compares the rest with what the form's rule sets.
pub(crate) fn rename_stmt<'a>(p: &mut Printer<'a>, s: View<'a, RenameStmt>) -> R {
    use ObjectType as O;
    let tag = NodeTag::RenameStmt;
    let n: RenameStmt = raw(p.ast, s.id().node(), tag)?;
    let what = "a RENAME with what its rule does not set";
    let base = RenameStmt {
        rename_type: n.rename_type,
        newname: n.newname,
        ..Default::default()
    };
    let t = n.rename_type;
    p.kw("ALTER");
    match t {
        O::ObjectDatabase | O::ObjectSchema | O::ObjectTablespace | O::ObjectRole => {
            let gram = RenameStmt {
                subname: n.subname,
                ..base
            };
            built(&n, &gram, tag, what)?;
            if t == O::ObjectRole {
                // `ALTER GROUP_P`, `ROLE` and `USER RoleId RENAME TO
                // RoleId` build the same tree.
                p.kw("ROLE");
                role_id(p, s.subname(), tag)?;
                p.kw("RENAME TO");
                return role_id(p, s.newname(), tag);
            }
            let (words, _) = kind(t).ok_or_else(|| invalid(Some(tag), what))?;
            p.kw(words);
            p.req_name(s.subname(), tag, Class::ColId)?;
        }
        O::ObjectTable
        | O::ObjectForeignTable
        | O::ObjectSequence
        | O::ObjectView
        | O::ObjectMatview
        | O::ObjectIndex => {
            let gram = RenameStmt {
                relation: n.relation,
                missing_ok: n.missing_ok,
                ..base
            };
            built(&n, &gram, tag, what)?;
            let (words, any) = relation_kind(t).ok_or_else(|| invalid(Some(tag), what))?;
            p.kw(words);
            if_exists(p, n.missing_ok);
            relation_name(p, s.relation(), any, tag)?;
        }
        O::ObjectColumn | O::ObjectTabconstraint => {
            let gram = RenameStmt {
                relation_type: if t == O::ObjectColumn {
                    n.relation_type
                } else {
                    O::default()
                },
                relation: n.relation,
                subname: n.subname,
                missing_ok: n.missing_ok,
                ..base
            };
            built(&n, &gram, tag, what)?;
            // A column of a table, a view, a materialized view or a
            // foreign table; a constraint of a table.
            let on = if t == O::ObjectColumn {
                n.relation_type
            } else {
                O::ObjectTable
            };
            let (words, any) = relation_kind(on)
                .filter(|_| !matches!(on, O::ObjectSequence | O::ObjectIndex))
                .ok_or_else(|| invalid(Some(tag), "RENAME COLUMN of a relation without columns"))?;
            p.kw(words);
            if_exists(p, n.missing_ok);
            relation_name(p, s.relation(), any, tag)?;
            p.kw(if t == O::ObjectColumn {
                "RENAME COLUMN"
            } else {
                "RENAME CONSTRAINT"
            });
            p.req_name(s.subname(), tag, Class::ColId)?;
            p.kw("TO");
            return p.req_name(s.newname(), tag, Class::ColId);
        }
        O::ObjectDomconstraint => {
            let gram = RenameStmt {
                object: n.object,
                subname: n.subname,
                ..base
            };
            built(&n, &gram, tag, what)?;
            p.kw("DOMAIN");
            object(p, Form::AnyName, s.object(), tag)?;
            p.kw("RENAME CONSTRAINT");
            p.req_name(s.subname(), tag, Class::ColId)?;
            p.kw("TO");
            return p.req_name(s.newname(), tag, Class::ColId);
        }
        O::ObjectPolicy | O::ObjectRule | O::ObjectTrigger => {
            // `name ON qualified_name`; POLICY alone takes IF EXISTS.
            let gram = RenameStmt {
                relation: n.relation,
                subname: n.subname,
                missing_ok: n.missing_ok && t == O::ObjectPolicy,
                ..base
            };
            built(&n, &gram, tag, what)?;
            let (words, _) = kind(t).ok_or_else(|| invalid(Some(tag), what))?;
            p.kw(words);
            if_exists(p, n.missing_ok);
            p.req_name(s.subname(), tag, Class::ColId)?;
            p.kw("ON");
            relation_name(p, s.relation(), false, tag)?;
        }
        O::ObjectAttribute => {
            let gram = RenameStmt {
                relation_type: O::ObjectType,
                relation: n.relation,
                subname: n.subname,
                behavior: n.behavior,
                ..base
            };
            built(&n, &gram, tag, what)?;
            // `makeRangeVarFromAnyName` (gram.y L19330-L19365) leaves
            // `inh` false.
            let rel = s
                .relation()
                .ok_or_else(|| invalid(Some(tag), "RENAME ATTRIBUTE without its type"))?;
            if rel.inh() || rel.relpersistence() != PERMANENT || rel.alias().is_some() {
                return Err(invalid(
                    Some(tag),
                    "a type's name that makeRangeVarFromAnyName does not build",
                ));
            }
            p.kw("TYPE");
            select::qualified_name(p, rel)?;
            p.kw("RENAME ATTRIBUTE");
            p.req_name(s.subname(), tag, Class::ColId)?;
            p.kw("TO");
            p.req_name(s.newname(), tag, Class::ColId)?;
            drop_behavior(p, n.behavior);
            return Ok(());
        }
        _ => {
            let (words, form) = alter_kind(t).filter(|_| renamed(t)).ok_or_else(|| {
                invalid(Some(tag), "RENAME of an object type that it does not take")
            })?;
            let gram = RenameStmt {
                object: n.object,
                ..base
            };
            built(&n, &gram, tag, what)?;
            p.kw(words);
            object(p, form, s.object(), tag)?;
        }
    }
    p.kw("RENAME TO");
    p.req_name(s.newname(), tag, Class::ColId)
}

/// `ALTER ... SET SCHEMA name` (`AlterObjectSchemaStmt`, gram.y
/// L10062-L10333).
pub(crate) fn alter_object_schema_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, AlterObjectSchemaStmt>,
) -> R {
    let tag = NodeTag::AlterObjectSchemaStmt;
    let n: AlterObjectSchemaStmt = raw(p.ast, s.id().node(), tag)?;
    let what = "a SET SCHEMA with what its rule does not set";
    let t = n.object_type;
    p.kw("ALTER");
    match relation_kind(t).filter(|_| t != ObjectType::ObjectIndex) {
        Some((words, any)) => {
            let gram = AlterObjectSchemaStmt {
                object_type: t,
                relation: n.relation,
                newschema: n.newschema,
                missing_ok: n.missing_ok,
                ..Default::default()
            };
            built(&n, &gram, tag, what)?;
            p.kw(words);
            if_exists(p, n.missing_ok);
            relation_name(p, s.relation(), any, tag)?;
        }
        None => {
            let (words, form) = alter_kind(t).filter(|_| moved(t)).ok_or_else(|| {
                invalid(
                    Some(tag),
                    "SET SCHEMA of an object type that it does not take",
                )
            })?;
            let gram = AlterObjectSchemaStmt {
                object_type: t,
                object: n.object,
                newschema: n.newschema,
                ..Default::default()
            };
            built(&n, &gram, tag, what)?;
            p.kw(words);
            object(p, form, s.object(), tag)?;
        }
    }
    p.kw("SET SCHEMA");
    p.req_name(s.newschema(), tag, Class::ColId)
}

/// `ALTER ... OWNER TO RoleSpec` (`AlterOwnerStmt`, gram.y
/// L10398-L10614), which never sets `relation`.
pub(crate) fn alter_owner_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterOwnerStmt>) -> R {
    let tag = NodeTag::AlterOwnerStmt;
    let n: AlterOwnerStmt = raw(p.ast, s.id().node(), tag)?;
    let t = n.object_type;
    let (words, form) = alter_kind(t).filter(|_| owned(t)).ok_or_else(|| {
        invalid(
            Some(tag),
            "OWNER TO of an object type that it does not take",
        )
    })?;
    let gram = AlterOwnerStmt {
        object_type: t,
        object: n.object,
        newowner: n.newowner,
        ..Default::default()
    };
    built(&n, &gram, tag, "an OWNER TO with a relation")?;
    p.kw("ALTER");
    p.kw(words);
    object(p, form, s.object(), tag)?;
    p.kw("OWNER TO");
    p.req(s.newowner().map(NodeRef::RoleSpec), tag, Role::RoleSpec)
}

/// `ALTER ... [NO] DEPENDS ON EXTENSION name` (`AlterObjectDependsStmt`,
/// gram.y L9988-L10050; `opt_no`, L10052-L10054).
pub(crate) fn alter_object_depends_stmt<'a>(
    p: &mut Printer<'a>,
    s: View<'a, AlterObjectDependsStmt>,
) -> R {
    use ObjectType as O;
    let tag = NodeTag::AlterObjectDependsStmt;
    let n: AlterObjectDependsStmt = raw(p.ast, s.id().node(), tag)?;
    let t = n.object_type;
    let gram = AlterObjectDependsStmt {
        object_type: t,
        relation: if signed(t) { None } else { n.relation },
        object: if matches!(t, O::ObjectMatview | O::ObjectIndex) {
            None
        } else {
            n.object
        },
        extname: n.extname,
        remove: n.remove,
    };
    built(
        &n,
        &gram,
        tag,
        "a DEPENDS ON EXTENSION with what its rule does not set",
    )?;
    p.kw("ALTER");
    match t {
        O::ObjectFunction | O::ObjectProcedure | O::ObjectRoutine => {
            let (words, form) = kind(t).ok_or_else(|| invalid(Some(tag), "no words"))?;
            p.kw(words);
            object(p, form, s.object(), tag)?;
        }
        O::ObjectTrigger => {
            // `name ON qualified_name`, the name a one-element list.
            let names = items(
                s.object()
                    .ok_or_else(|| invalid(Some(tag), "a trigger without its name"))?,
                tag,
            )?;
            if names.len() != 1 {
                return Err(invalid(Some(tag), "a trigger's name of more than one part"));
            }
            p.kw("TRIGGER");
            name_at(p, names, 0, tag)?;
            p.kw("ON");
            relation_name(p, s.relation(), false, tag)?;
        }
        O::ObjectMatview | O::ObjectIndex => {
            let (words, _) = relation_kind(t).ok_or_else(|| invalid(Some(tag), "no words"))?;
            p.kw(words);
            relation_name(p, s.relation(), false, tag)?;
        }
        _ => {
            return Err(invalid(
                Some(tag),
                "DEPENDS ON EXTENSION of an object type that it does not take",
            ));
        }
    }
    if n.remove {
        p.kw("NO");
    }
    p.kw("DEPENDS ON EXTENSION");
    let ext = s
        .extname()
        .ok_or_else(|| invalid(Some(tag), "DEPENDS ON EXTENSION without the extension"))?;
    p.name(ext.sval(), Class::ColId)
}
