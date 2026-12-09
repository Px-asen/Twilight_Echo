//! Exercise the actual GPUI dispatch tree through its test-support entry.
//! The vendored full test target needs unrelated fonts absent from this checkout.

#[test]
fn full_layout_rollback_rebuilds_deferred_dispatch_ancestry() {
    gpui::truncate_active_deferred_tree_then_rebuild_has_no_stale_parent();
}

#[test]
fn partial_layout_rollback_preserves_context_and_view_ancestors() {
    gpui::truncate_active_deferred_suffix_preserves_ancestor_stacks();
}
