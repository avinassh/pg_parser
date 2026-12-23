//! Operator classes and families: CREATE OPERATOR CLASS, CREATE
//! OPERATOR FAMILY, and ALTER OPERATOR FAMILY's ADD and DROP.
//!
//! Each item of a class or a family is a `CreateOpClassItem`, of one of
//! three kinds, and the fields that gram.y sets say which form built it
//! (`opclass_item`, L6698-L6749; `opclass_drop`, L6804-L6823):
//!
//! ```text
//!   OPERATOR n op [FOR ORDER BY f]          name: op alone      order_family
//!   OPERATOR n op (t, t) [FOR ORDER BY f]   name: op, types     order_family
//!   FUNCTION n [(t, ...)] signature         name                class_args
//!   STORAGE t                               storedtype
//!   OPERATOR n (t, ...)     in DROP         class_args
//!   FUNCTION n (t, ...)     in DROP         class_args
//! ```

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{
    AlterOpFamilyStmt, CreateOpClassItem, CreateOpClassStmt, CreateOpFamilyStmt, NodeTag,
    OPCLASS_ITEM_FUNCTION as FUNCTION, OPCLASS_ITEM_OPERATOR as OPERATOR,
    OPCLASS_ITEM_STORAGETYPE as STORAGE, ObjectWithArgs,
};

use crate::machine::{Printer, R, invalid};
use crate::object;
use crate::out::{Class, Punct};
use crate::parts::{built, raw, typename};

/// `CREATE OPERATOR CLASS any_name [DEFAULT] FOR TYPE Typename USING
/// name [FAMILY any_name] AS item, ...` (`CreateOpClassStmt`, gram.y
/// L6677-L6691).
pub(crate) fn create_op_class_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateOpClassStmt>) -> R {
    let tag = NodeTag::CreateOpClassStmt;
    p.kw("CREATE OPERATOR CLASS");
    p.dotted(s.opclassname(), Class::ColId, tag)?;
    if s.is_default() {
        p.kw("DEFAULT");
    }
    p.kw("FOR TYPE");
    let t = s
        .datatype()
        .ok_or_else(|| invalid(Some(tag), "an operator class without a type"))?;
    typename(p, t)?;
    p.kw("USING");
    p.req_name(s.amname(), tag, Class::ColId)?;
    // `opt_opfamily` (L6755-L6757).
    if !s.opfamilyname().is_empty() {
        p.kw("FAMILY");
        p.dotted(s.opfamilyname(), Class::ColId, tag)?;
    }
    p.kw("AS");
    items(p, s.items(), false, tag)
}

/// `CREATE OPERATOR FAMILY any_name USING name` (`CreateOpFamilyStmt`,
/// gram.y L6765-L6774).
pub(crate) fn create_op_family_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreateOpFamilyStmt>) -> R {
    let tag = NodeTag::CreateOpFamilyStmt;
    p.kw("CREATE OPERATOR FAMILY");
    p.dotted(s.opfamilyname(), Class::ColId, tag)?;
    p.kw("USING");
    p.req_name(s.amname(), tag, Class::ColId)
}

/// `ALTER OPERATOR FAMILY any_name USING name ADD item, ...` or `...
/// DROP item, ...` (`AlterOpFamilyStmt`, gram.y L6776-L6797).
pub(crate) fn alter_op_family_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterOpFamilyStmt>) -> R {
    let tag = NodeTag::AlterOpFamilyStmt;
    p.kw("ALTER OPERATOR FAMILY");
    p.dotted(s.opfamilyname(), Class::ColId, tag)?;
    p.kw("USING");
    p.req_name(s.amname(), tag, Class::ColId)?;
    p.kw(if s.is_drop() { "DROP" } else { "ADD" });
    items(p, s.items(), s.is_drop(), tag)
}

/// The items of a class or of a family's ADD (`opclass_item_list`,
/// gram.y L6693-L6696), or of a family's DROP (`opclass_drop_list`,
/// L6799-L6802): one at least.
fn items<'a>(p: &mut Printer<'a>, list: ListRef<'a>, drop: bool, tag: NodeTag) -> R {
    if list.is_empty() {
        return Err(invalid(Some(tag), "no items"));
    }
    for (i, node) in list.iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        let Some(NodeRef::CreateOpClassItem(item)) = node else {
            return Err(invalid(
                Some(tag),
                "an item that is not a CreateOpClassItem",
            ));
        };
        if drop {
            opclass_drop(p, item)?;
        } else {
            opclass_item(p, item)?;
        }
    }
    Ok(())
}

/// An item of a class, or of a family's ADD (`opclass_item`, gram.y
/// L6698-L6749).
fn opclass_item<'a>(p: &mut Printer<'a>, item: View<'a, CreateOpClassItem>) -> R {
    let tag = NodeTag::CreateOpClassItem;
    let node: CreateOpClassItem = raw(p.ast, item.id().node(), tag)?;
    let base = CreateOpClassItem {
        itemtype: node.itemtype,
        ..Default::default()
    };
    let gram = match node.itemtype {
        OPERATOR => CreateOpClassItem {
            name: node.name,
            number: node.number,
            order_family: node.order_family,
            ..base
        },
        FUNCTION => CreateOpClassItem {
            name: node.name,
            number: node.number,
            class_args: node.class_args,
            ..base
        },
        STORAGE => CreateOpClassItem {
            storedtype: node.storedtype,
            ..base
        },
        _ => return Err(invalid(Some(tag), "an item of no kind that gram.y has")),
    };
    built(&node, &gram, tag, "an item with what its kind does not set")?;
    if node.itemtype == STORAGE {
        p.kw("STORAGE");
        let t = item
            .storedtype()
            .ok_or_else(|| invalid(Some(tag), "STORAGE without a type"))?;
        return typename(p, t);
    }
    let o = item
        .name()
        .ok_or_else(|| invalid(Some(tag), "an operator or a function without a name"))?;
    if node.itemtype == OPERATOR {
        p.kw("OPERATOR");
        number(p, node.number, tag)?;
        if o.objargs().is_empty() {
            // `any_operator`: the action makes the ObjectWithArgs with
            // makeNode and sets its name alone.
            let owa: ObjectWithArgs = raw(p.ast, o.id().node(), NodeTag::ObjectWithArgs)?;
            let gram = ObjectWithArgs {
                objname: owa.objname,
                ..Default::default()
            };
            built(
                &owa,
                &gram,
                NodeTag::ObjectWithArgs,
                "an operator without types that has more than its name",
            )?;
            object::any_operator(p, o.objname(), NodeTag::ObjectWithArgs)?;
        } else {
            object::operator_with_argtypes(p, o)?;
        }
        // `opclass_purpose` (L6759-L6762): FOR SEARCH builds what no
        // purpose does.
        if !item.order_family().is_empty() {
            p.kw("FOR ORDER BY");
            p.dotted(item.order_family(), Class::ColId, tag)?;
        }
    } else {
        p.kw("FUNCTION");
        number(p, node.number, tag)?;
        if !item.class_args().is_empty() {
            type_list(p, item.class_args(), tag)?;
        }
        object::function_with_argtypes(p, o)?;
    }
    Ok(())
}

/// An item of a family's DROP: `OPERATOR n (t, ...)` or `FUNCTION n (t,
/// ...)` (`opclass_drop`, gram.y L6804-L6823).
fn opclass_drop<'a>(p: &mut Printer<'a>, item: View<'a, CreateOpClassItem>) -> R {
    let tag = NodeTag::CreateOpClassItem;
    let node: CreateOpClassItem = raw(p.ast, item.id().node(), tag)?;
    let gram = CreateOpClassItem {
        itemtype: node.itemtype,
        number: node.number,
        class_args: node.class_args,
        ..Default::default()
    };
    built(
        &node,
        &gram,
        tag,
        "a dropped item with more than its number and types",
    )?;
    p.kw(match node.itemtype {
        OPERATOR => "OPERATOR",
        FUNCTION => "FUNCTION",
        _ => {
            return Err(invalid(
                Some(tag),
                "a dropped item that is no operator or function",
            ));
        }
    });
    number(p, node.number, tag)?;
    type_list(p, item.class_args(), tag)
}

/// A strategy or support number: `Iconst` (gram.y L17452), which the
/// scanner never reads as negative.
fn number(p: &mut Printer<'_>, n: i32, tag: NodeTag) -> R {
    if n < 0 {
        return Err(invalid(Some(tag), "a negative strategy or support number"));
    }
    p.int(i64::from(n));
    Ok(())
}

/// `'(' type_list ')'` (`type_list`, gram.y L16745-L16747): `Typename`s,
/// one at least.
fn type_list<'a>(p: &mut Printer<'a>, list: ListRef<'a>, tag: NodeTag) -> R {
    if list.is_empty() {
        return Err(invalid(Some(tag), "an empty list of types"));
    }
    p.p(Punct::Open);
    for (i, t) in list.iter().enumerate() {
        if i > 0 {
            p.p(Punct::Comma);
        }
        let Some(NodeRef::TypeName(t)) = t else {
            return Err(invalid(Some(tag), "a list of types that holds no type"));
        };
        typename(p, t)?;
    }
    p.p(Punct::Close);
    Ok(())
}
