//! Statements: the printer of each statement type.
//!
//! Each statement class of `pg-difftest check` (decision D47) gets a
//! module of its own, or several where it is large, as other DDL is, and
//! this match sends each node type to one, so that work on one class does
//! not touch another's file.
//!
//! [`place`] says of every node type where a raw parse tree holds it, and
//! the wildcards of [`stmt`] and of [`json::expr`](crate::json::expr) take
//! their error from it. It is a match on `NodeTag` without a wildcard, so
//! a node type that a new major adds does not compile until it is placed
//! (decision D117).

use pg_ast::NodeTag;
use pg_ast::view::NodeRef;

use crate::machine::{Printer, R, Sel, invalid};
use crate::{
    call, copy, cursor, database, define, dml, explain, extension, foreign, func, grant, maint,
    merge, notify, object, opclass, policy, publication, relation, role, schema, select, session,
    stats, subscription, table, tablespace, trigger,
};

/// Prints the statement `node`.
pub(crate) fn stmt<'a>(p: &mut Printer<'a>, node: NodeRef<'a>) -> R {
    match node {
        NodeRef::SelectStmt(_) => select::select_stmt(p, node, Sel::Plain),
        NodeRef::InsertStmt(i) => dml::insert_stmt(p, i),
        NodeRef::UpdateStmt(u) => dml::update_stmt(p, u),
        NodeRef::DeleteStmt(d) => dml::delete_stmt(p, d),
        NodeRef::MergeStmt(m) => merge::merge_stmt(p, m),
        NodeRef::CreateStmt(s) => table::create_stmt(p, s),
        NodeRef::CreateForeignTableStmt(s) => table::create_foreign_table_stmt(p, s),
        NodeRef::CreateTableAsStmt(s) => table::create_table_as_stmt(p, s),
        NodeRef::IndexStmt(s) => table::index_stmt(p, s),
        NodeRef::AlterTableStmt(s) => table::alter_table_stmt(p, s),
        NodeRef::AlterTableMoveAllStmt(s) => table::alter_table_move_all_stmt(p, s),
        NodeRef::DropStmt(s) => object::drop_stmt(p, s),
        NodeRef::CommentStmt(s) => object::comment_stmt(p, s),
        NodeRef::SecLabelStmt(s) => object::sec_label_stmt(p, s),
        NodeRef::AlterExtensionContentsStmt(s) => object::alter_extension_contents_stmt(p, s),
        NodeRef::RenameStmt(s) => object::rename_stmt(p, s),
        NodeRef::AlterObjectSchemaStmt(s) => object::alter_object_schema_stmt(p, s),
        NodeRef::AlterOwnerStmt(s) => object::alter_owner_stmt(p, s),
        NodeRef::AlterObjectDependsStmt(s) => object::alter_object_depends_stmt(p, s),
        NodeRef::CreateFunctionStmt(s) => func::create_function_stmt(p, s),
        NodeRef::AlterFunctionStmt(s) => func::alter_function_stmt(p, s),
        NodeRef::CreateCastStmt(s) => func::create_cast_stmt(p, s),
        NodeRef::CreateConversionStmt(s) => func::create_conversion_stmt(p, s),
        NodeRef::CreateTransformStmt(s) => func::create_transform_stmt(p, s),
        NodeRef::CreatePlangStmt(s) => func::create_plang_stmt(p, s),
        NodeRef::DefineStmt(s) => define::define_stmt(p, s),
        NodeRef::CompositeTypeStmt(s) => define::composite_type_stmt(p, s),
        NodeRef::CreateEnumStmt(s) => define::create_enum_stmt(p, s),
        NodeRef::CreateRangeStmt(s) => define::create_range_stmt(p, s),
        NodeRef::AlterEnumStmt(s) => define::alter_enum_stmt(p, s),
        NodeRef::AlterTypeStmt(s) => define::alter_type_stmt(p, s),
        NodeRef::AlterOperatorStmt(s) => define::alter_operator_stmt(p, s),
        NodeRef::CreateDomainStmt(s) => define::create_domain_stmt(p, s),
        NodeRef::AlterDomainStmt(s) => define::alter_domain_stmt(p, s),
        NodeRef::AlterTsdictionaryStmt(s) => define::alter_ts_dictionary_stmt(p, s),
        NodeRef::AlterTsconfigurationStmt(s) => define::alter_ts_configuration_stmt(p, s),
        NodeRef::AlterCollationStmt(s) => define::alter_collation_stmt(p, s),
        NodeRef::CreateOpClassStmt(s) => opclass::create_op_class_stmt(p, s),
        NodeRef::CreateOpFamilyStmt(s) => opclass::create_op_family_stmt(p, s),
        NodeRef::AlterOpFamilyStmt(s) => opclass::alter_op_family_stmt(p, s),
        NodeRef::CreateSeqStmt(s) => relation::create_seq_stmt(p, s),
        NodeRef::AlterSeqStmt(s) => relation::alter_seq_stmt(p, s),
        NodeRef::ViewStmt(s) => relation::view_stmt(p, s),
        NodeRef::RuleStmt(s) => relation::rule_stmt(p, s),
        NodeRef::CreateSchemaStmt(s) => schema::create_schema_stmt(p, s),
        NodeRef::CreateTrigStmt(s) => trigger::create_trig_stmt(p, s),
        NodeRef::CreateEventTrigStmt(s) => trigger::create_event_trig_stmt(p, s),
        NodeRef::AlterEventTrigStmt(s) => trigger::alter_event_trig_stmt(p, s),
        NodeRef::CreateRoleStmt(s) => role::create_role_stmt(p, s),
        NodeRef::AlterRoleStmt(s) => role::alter_role_stmt(p, s),
        NodeRef::AlterRoleSetStmt(s) => role::alter_role_set_stmt(p, s),
        NodeRef::DropRoleStmt(s) => role::drop_role_stmt(p, s),
        NodeRef::CreatePolicyStmt(s) => policy::create_policy_stmt(p, s),
        NodeRef::AlterPolicyStmt(s) => policy::alter_policy_stmt(p, s),
        NodeRef::CreateStatsStmt(s) => stats::create_stats_stmt(p, s),
        NodeRef::AlterStatsStmt(s) => stats::alter_stats_stmt(p, s),
        NodeRef::CreateExtensionStmt(s) => extension::create_extension_stmt(p, s),
        NodeRef::AlterExtensionStmt(s) => extension::alter_extension_stmt(p, s),
        NodeRef::CreateAmStmt(s) => extension::create_am_stmt(p, s),
        NodeRef::CreateFdwStmt(s) => foreign::create_fdw_stmt(p, s),
        NodeRef::AlterFdwStmt(s) => foreign::alter_fdw_stmt(p, s),
        NodeRef::CreateForeignServerStmt(s) => foreign::create_foreign_server_stmt(p, s),
        NodeRef::AlterForeignServerStmt(s) => foreign::alter_foreign_server_stmt(p, s),
        NodeRef::CreateUserMappingStmt(s) => foreign::create_user_mapping_stmt(p, s),
        NodeRef::AlterUserMappingStmt(s) => foreign::alter_user_mapping_stmt(p, s),
        NodeRef::DropUserMappingStmt(s) => foreign::drop_user_mapping_stmt(p, s),
        NodeRef::ImportForeignSchemaStmt(s) => foreign::import_foreign_schema_stmt(p, s),
        NodeRef::CreateTableSpaceStmt(s) => tablespace::create_table_space_stmt(p, s),
        NodeRef::DropTableSpaceStmt(s) => tablespace::drop_table_space_stmt(p, s),
        NodeRef::AlterTableSpaceOptionsStmt(s) => tablespace::alter_table_space_options_stmt(p, s),
        NodeRef::CreatedbStmt(s) => database::createdb_stmt(p, s),
        NodeRef::AlterDatabaseStmt(s) => database::alter_database_stmt(p, s),
        NodeRef::AlterDatabaseRefreshCollStmt(s) => {
            database::alter_database_refresh_coll_stmt(p, s)
        }
        NodeRef::AlterDatabaseSetStmt(s) => database::alter_database_set_stmt(p, s),
        NodeRef::DropdbStmt(s) => database::dropdb_stmt(p, s),
        NodeRef::CreatePublicationStmt(s) => publication::create_publication_stmt(p, s),
        NodeRef::AlterPublicationStmt(s) => publication::alter_publication_stmt(p, s),
        NodeRef::CreateSubscriptionStmt(s) => subscription::create_subscription_stmt(p, s),
        NodeRef::AlterSubscriptionStmt(s) => subscription::alter_subscription_stmt(p, s),
        NodeRef::DropSubscriptionStmt(s) => subscription::drop_subscription_stmt(p, s),
        NodeRef::GrantStmt(s) => grant::grant_stmt(p, s),
        NodeRef::GrantRoleStmt(s) => grant::grant_role_stmt(p, s),
        NodeRef::AlterDefaultPrivilegesStmt(s) => grant::alter_default_privileges_stmt(p, s),
        NodeRef::VariableSetStmt(s) => session::variable_set_stmt(p, s),
        NodeRef::VariableShowStmt(s) => session::variable_show_stmt(p, s),
        NodeRef::AlterSystemStmt(s) => session::alter_system_stmt(p, s),
        NodeRef::ConstraintsSetStmt(s) => session::constraints_set_stmt(p, s),
        NodeRef::DiscardStmt(s) => session::discard_stmt(p, s),
        NodeRef::TransactionStmt(s) => session::transaction_stmt(p, s),
        NodeRef::DeclareCursorStmt(s) => cursor::declare_cursor_stmt(p, s),
        NodeRef::FetchStmt(s) => cursor::fetch_stmt(p, s),
        NodeRef::ClosePortalStmt(s) => cursor::close_portal_stmt(p, s),
        NodeRef::PrepareStmt(s) => cursor::prepare_stmt(p, s),
        NodeRef::ExecuteStmt(e) => table::execute(p, e),
        NodeRef::DeallocateStmt(s) => cursor::deallocate_stmt(p, s),
        NodeRef::VacuumStmt(s) => maint::vacuum_stmt(p, s),
        #[cfg(feature = "pg18")]
        NodeRef::ClusterStmt(s) => maint::cluster_stmt(p, s),
        #[cfg(not(feature = "pg18"))]
        NodeRef::RepackStmt(s) => maint::repack_stmt(p, s),
        NodeRef::ReindexStmt(s) => maint::reindex_stmt(p, s),
        NodeRef::LockStmt(s) => maint::lock_stmt(p, s),
        NodeRef::TruncateStmt(s) => maint::truncate_stmt(p, s),
        NodeRef::RefreshMatViewStmt(s) => maint::refresh_mat_view_stmt(p, s),
        NodeRef::CheckPointStmt(s) => maint::check_point_stmt(p, s),
        NodeRef::LoadStmt(s) => maint::load_stmt(p, s),
        #[cfg(not(feature = "pg18"))]
        NodeRef::WaitStmt(s) => maint::wait_stmt(p, s),
        NodeRef::DropOwnedStmt(s) => maint::drop_owned_stmt(p, s),
        NodeRef::ReassignOwnedStmt(s) => maint::reassign_owned_stmt(p, s),
        NodeRef::CallStmt(s) => call::call_stmt(p, s),
        NodeRef::DoStmt(s) => call::do_stmt(p, s),
        NodeRef::NotifyStmt(s) => notify::notify_stmt(p, s),
        NodeRef::ListenStmt(s) => notify::listen_stmt(p, s),
        NodeRef::UnlistenStmt(s) => notify::unlisten_stmt(p, s),
        NodeRef::ExplainStmt(s) => explain::explain_stmt(p, s),
        NodeRef::CopyStmt(s) => copy::copy_stmt(p, s),
        // A function's body prints its own (func.rs).
        NodeRef::ReturnStmt(_) => Err(invalid(
            Some(NodeTag::ReturnStmt),
            "RETURN outside a function's body",
        )),
        // Every statement type has its arm above, so this is a node that
        // gram.y never puts where a statement goes, or a statement of a new
        // major whose arm is still to be written.
        _ => Err(invalid(
            Some(node.tag()),
            match place(node.tag()) {
                Place::Statement => "a statement that has no printer",
                Place::Expression | Place::Part => {
                    "a node that is not a statement where gram.y puts one"
                }
                Place::Nowhere => "a node that no raw parse tree holds",
            },
        )),
    }
}

/// Where a raw parse tree holds the nodes of a type, which says what prints
/// them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Place {
    /// As a statement: an arm of [`stmt`] prints it, or func.rs, which
    /// prints a function's body with its `ReturnStmt`s.
    Statement,
    /// As an expression: an arm of [`expr::expr`](crate::expr::expr) or of
    /// [`json::expr`](crate::json::expr) prints it.
    Expression,
    /// As another part of a node: that node's printer prints it.
    Part,
    /// Nowhere, so nothing prints it.
    Nowhere,
}

/// The place of a node type.
///
/// `NodeRef` is `#[non_exhaustive]`, so the matches that send a node to its
/// printer need a wildcard, and compile without an arm for a node type that
/// a new major adds. This match has none: such a type does not compile
/// until it is in one of these lists, and [`Place`] says where its printer
/// goes.
pub(crate) fn place(tag: NodeTag) -> Place {
    use NodeTag as T;
    match tag {
        T::InsertStmt
        | T::DeleteStmt
        | T::UpdateStmt
        | T::MergeStmt
        | T::SelectStmt
        | T::ReturnStmt
        | T::CreateSchemaStmt
        | T::AlterTableStmt
        | T::AlterCollationStmt
        | T::AlterDomainStmt
        | T::GrantStmt
        | T::GrantRoleStmt
        | T::AlterDefaultPrivilegesStmt
        | T::CopyStmt
        | T::VariableSetStmt
        | T::VariableShowStmt
        | T::CreateStmt
        | T::CreateTableSpaceStmt
        | T::DropTableSpaceStmt
        | T::AlterTableSpaceOptionsStmt
        | T::AlterTableMoveAllStmt
        | T::CreateExtensionStmt
        | T::AlterExtensionStmt
        | T::AlterExtensionContentsStmt
        | T::CreateFdwStmt
        | T::AlterFdwStmt
        | T::CreateForeignServerStmt
        | T::AlterForeignServerStmt
        | T::CreateForeignTableStmt
        | T::CreateUserMappingStmt
        | T::AlterUserMappingStmt
        | T::DropUserMappingStmt
        | T::ImportForeignSchemaStmt
        | T::CreatePolicyStmt
        | T::AlterPolicyStmt
        | T::CreateAmStmt
        | T::CreateTrigStmt
        | T::CreateEventTrigStmt
        | T::AlterEventTrigStmt
        | T::CreatePlangStmt
        | T::CreateRoleStmt
        | T::AlterRoleStmt
        | T::AlterRoleSetStmt
        | T::DropRoleStmt
        | T::CreateSeqStmt
        | T::AlterSeqStmt
        | T::DefineStmt
        | T::CreateDomainStmt
        | T::CreateOpClassStmt
        | T::CreateOpFamilyStmt
        | T::AlterOpFamilyStmt
        | T::DropStmt
        | T::TruncateStmt
        | T::CommentStmt
        | T::SecLabelStmt
        | T::DeclareCursorStmt
        | T::ClosePortalStmt
        | T::FetchStmt
        | T::IndexStmt
        | T::CreateStatsStmt
        | T::AlterStatsStmt
        | T::CreateFunctionStmt
        | T::AlterFunctionStmt
        | T::DoStmt
        | T::CallStmt
        | T::RenameStmt
        | T::AlterObjectDependsStmt
        | T::AlterObjectSchemaStmt
        | T::AlterOwnerStmt
        | T::AlterOperatorStmt
        | T::AlterTypeStmt
        | T::RuleStmt
        | T::NotifyStmt
        | T::ListenStmt
        | T::UnlistenStmt
        | T::TransactionStmt
        | T::CompositeTypeStmt
        | T::CreateEnumStmt
        | T::CreateRangeStmt
        | T::AlterEnumStmt
        | T::ViewStmt
        | T::LoadStmt
        | T::CreatedbStmt
        | T::AlterDatabaseStmt
        | T::AlterDatabaseRefreshCollStmt
        | T::AlterDatabaseSetStmt
        | T::DropdbStmt
        | T::AlterSystemStmt
        | T::VacuumStmt
        | T::ExplainStmt
        | T::CreateTableAsStmt
        | T::RefreshMatViewStmt
        | T::CheckPointStmt
        | T::DiscardStmt
        | T::LockStmt
        | T::ConstraintsSetStmt
        | T::ReindexStmt
        | T::CreateConversionStmt
        | T::CreateCastStmt
        | T::CreateTransformStmt
        | T::PrepareStmt
        | T::ExecuteStmt
        | T::DeallocateStmt
        | T::DropOwnedStmt
        | T::ReassignOwnedStmt
        | T::AlterTsdictionaryStmt
        | T::AlterTsconfigurationStmt
        | T::CreatePublicationStmt
        | T::AlterPublicationStmt
        | T::CreateSubscriptionStmt
        | T::AlterSubscriptionStmt
        | T::DropSubscriptionStmt => Place::Statement,
        #[cfg(feature = "pg18")]
        T::ClusterStmt => Place::Statement,
        #[cfg(not(feature = "pg18"))]
        T::RepackStmt | T::WaitStmt => Place::Statement,

        T::GroupingFunc
        | T::MergeSupportFunc
        | T::BoolExpr
        | T::SubLink
        | T::CaseExpr
        | T::RowExpr
        | T::CoalesceExpr
        | T::MinMaxExpr
        | T::SqlvalueFunction
        | T::XmlExpr
        | T::JsonIsPredicate
        | T::NullTest
        | T::BooleanTest
        | T::SetToDefault
        | T::ColumnRef
        | T::ParamRef
        | T::AExpr
        | T::AConst
        | T::TypeCast
        | T::CollateClause
        | T::FuncCall
        | T::AIndirection
        | T::AArrayExpr
        | T::XmlSerialize
        | T::JsonFuncExpr
        | T::JsonParseExpr
        | T::JsonScalarExpr
        | T::JsonSerializeExpr
        | T::JsonObjectConstructor
        | T::JsonArrayConstructor
        | T::JsonArrayQueryConstructor
        | T::JsonObjectAgg
        | T::JsonArrayAgg => Place::Expression,

        // `deparse` itself takes a `RawStmt`, and the `PLAssignStmt` of
        // PL/pgSQL's modes.
        T::List
        | T::Alias
        | T::RangeVar
        | T::IntoClause
        | T::NamedArgExpr
        | T::CaseWhen
        | T::JsonFormat
        | T::JsonReturning
        | T::JsonValueExpr
        | T::JsonBehavior
        | T::CurrentOfExpr
        | T::JoinExpr
        | T::TypeName
        | T::RoleSpec
        | T::AStar
        | T::AIndices
        | T::ResTarget
        | T::MultiAssignRef
        | T::SortBy
        | T::WindowDef
        | T::RangeSubselect
        | T::RangeFunction
        | T::RangeTableFunc
        | T::RangeTableFuncCol
        | T::RangeTableSample
        | T::ColumnDef
        | T::TableLikeClause
        | T::IndexElem
        | T::DefElem
        | T::LockingClause
        | T::PartitionElem
        | T::PartitionSpec
        | T::PartitionBoundSpec
        | T::PartitionCmd
        | T::GroupingSet
        | T::WithClause
        | T::InferClause
        | T::OnConflictClause
        | T::CtesearchClause
        | T::CtecycleClause
        | T::CommonTableExpr
        | T::MergeWhenClause
        | T::ReturningOption
        | T::ReturningClause
        | T::TriggerTransition
        | T::JsonOutput
        | T::JsonArgument
        | T::JsonTablePathSpec
        | T::JsonTable
        | T::JsonTableColumn
        | T::JsonKeyValue
        | T::JsonAggConstructor
        | T::RawStmt
        | T::PlassignStmt
        | T::AlterTableCmd
        | T::AtalterConstraint
        | T::ReplicaIdentityStmt
        | T::ObjectWithArgs
        | T::AccessPriv
        | T::Constraint
        | T::CreateOpClassItem
        | T::StatsElem
        | T::FunctionParameter
        | T::VacuumRelation
        | T::PublicationTable
        | T::PublicationObjSpec
        | T::Integer
        | T::Float
        | T::Boolean
        | T::String
        | T::BitString => Place::Part,

        // pg-ast has these because a field can point to one, and gram.y
        // never builds one: parse analysis fills in `CallStmt.funcexpr`
        // (parsenodes.h L3613-L3614) and `IntoClause.viewQuery`, which
        // gram.y leaves NULL ("filled at analysis time", L4908), and its
        // `Query` holds the other two, as `jointree` and `onConflict`.
        T::FuncExpr | T::FromExpr | T::OnConflictExpr | T::Query => Place::Nowhere,
        // PostgreSQL 19's `ALL TABLES` or `ALL SEQUENCES` of a publication
        // (gram.y L10907-L10921 at REL_19_0): gram.y builds one, and
        // `preprocess_pub_all_objtype_list` (L19881-L19918 at REL_19_0)
        // takes it apart for the statement's fields.
        #[cfg(not(feature = "pg18"))]
        T::PublicationAllObjSpec => Place::Nowhere,
    }
}
