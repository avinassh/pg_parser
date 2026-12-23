//! Row security policies: CREATE POLICY and ALTER POLICY.

use pg_ast::view::{ListRef, NodeRef, View};
use pg_ast::{AlterPolicyStmt, CreatePolicyStmt, NodeTag, RangeVar, RoleSpecType};

use crate::machine::{Printer, R, Role, invalid};
use crate::out::{Class, Punct};
use crate::parts::role_list;
use crate::prec::Ex;
use crate::select;

/// `CREATE POLICY` (gram.y L5900-L5916):
///
/// ```text
/// CREATE POLICY name ON table [AS RESTRICTIVE] [FOR command]
///   [TO role [, ...]] [USING (a_expr)] [WITH CHECK (a_expr)]
/// ```
///
/// What gram.y fills in for a clause left out prints as nothing: `AS
/// PERMISSIVE` (`RowSecurityDefaultPermissive`, L5953-L5969), `FOR ALL`
/// (`RowSecurityDefaultForCmd`, L5971-L5974) and `TO public`
/// (`RowSecurityDefaultToRole`, L5943-L5946).
pub(crate) fn create_policy_stmt<'a>(p: &mut Printer<'a>, s: View<'a, CreatePolicyStmt>) -> R {
    let tag = NodeTag::CreatePolicyStmt;
    p.kw("CREATE POLICY");
    name_on_table(p, s.policy_name(), s.table(), tag)?;
    if !s.permissive() {
        p.kw("AS RESTRICTIVE");
    }
    // `row_security_cmd` (L5976-L5982).
    let command = match s.cmd_name() {
        Some("all") => None,
        Some("select") => Some("SELECT"),
        Some("insert") => Some("INSERT"),
        Some("update") => Some("UPDATE"),
        Some("delete") => Some("DELETE"),
        _ => {
            return Err(invalid(
                Some(tag),
                "a policy's command that row_security_cmd does not give",
            ));
        }
    };
    if let Some(command) = command {
        p.kw("FOR");
        p.kw(command);
    }
    if !public_alone(s.roles()) {
        p.kw("TO");
        role_list(p, s.roles(), tag)?;
    }
    using_and_check(p, s.qual(), s.with_check());
    Ok(())
}

/// `ALTER POLICY` (gram.y L5918-L5931), whose roles are empty without
/// `TO` (`RowSecurityOptionalToRole`, L5948-L5951):
///
/// ```text
/// ALTER POLICY name ON table [TO role [, ...]] [USING (a_expr)]
///   [WITH CHECK (a_expr)]
/// ```
pub(crate) fn alter_policy_stmt<'a>(p: &mut Printer<'a>, s: View<'a, AlterPolicyStmt>) -> R {
    let tag = NodeTag::AlterPolicyStmt;
    p.kw("ALTER POLICY");
    name_on_table(p, s.policy_name(), s.table(), tag)?;
    if !s.roles().is_empty() {
        p.kw("TO");
        role_list(p, s.roles(), tag)?;
    }
    using_and_check(p, s.qual(), s.with_check());
    Ok(())
}

/// `name ON qualified_name`.
fn name_on_table<'a>(
    p: &mut Printer<'a>,
    name: Option<&'a str>,
    table: Option<View<'a, RangeVar>>,
    tag: NodeTag,
) -> R {
    p.req_name(name, tag, Class::ColId)?;
    p.kw("ON");
    let table = table.ok_or_else(|| invalid(Some(tag), "a policy without a table"))?;
    select::plain_rel(p, NodeRef::RangeVar(table))
}

/// Whether `roles` is what `RowSecurityDefaultToRole` gives without
/// `TO`: `public` alone.
fn public_alone(roles: ListRef<'_>) -> bool {
    let mut items = roles.iter();
    matches!(
        (items.next(), items.next()),
        (Some(Some(NodeRef::RoleSpec(r))), None)
            if r.roletype() == RoleSpecType::RolespecPublic && r.rolename().is_none()
    )
}

/// `RowSecurityOptionalExpr` and `RowSecurityOptionalWithCheck` (gram.y
/// L5933-L5941).
fn using_and_check<'a>(p: &mut Printer<'a>, qual: Option<NodeRef<'a>>, check: Option<NodeRef<'a>>) {
    if let Some(qual) = qual {
        p.kw("USING");
        p.p(Punct::Open);
        p.node(qual, Role::Expr(Ex::TOP));
        p.p(Punct::Close);
    }
    if let Some(check) = check {
        p.kw("WITH CHECK");
        p.p(Punct::Open);
        p.node(check, Role::Expr(Ex::TOP));
        p.p(Punct::Close);
    }
}
