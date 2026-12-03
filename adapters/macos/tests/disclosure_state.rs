// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

//! Disclosure and expanded states exposed through the macOS accessibility interface.

use accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Role, Toggled, TreeId, TreeInfo,
    TreeUpdate,
};
use accesskit_macos::Adapter;
use objc2::{msg_send, msg_send_id, rc::Id, runtime::Sel, sel};
use objc2_app_kit::{NSApplication, NSView};
use objc2_foundation::{MainThreadMarker, NSArray, NSInteger, NSObject, NSRect};
use std::ffi::c_void;

const ROOT: NodeId = NodeId(0);
const TREE: NodeId = NodeId(1);
const GROUP: NodeId = NodeId(2);
const MEMBER: NodeId = NodeId(3);
const COLLAPSED_GROUP: NodeId = NodeId(4);
const UNLEVELED: NodeId = NodeId(5);
const COMBO_BOX: NodeId = NodeId(6);
const MENU_BUTTON: NodeId = NodeId(7);
const TOGGLE: NodeId = NodeId(8);
const GROUP_LABEL: NodeId = NodeId(9);
const OVERSIZED: NodeId = NodeId(10);
const COLLAPSED_MEMBER: NodeId = NodeId(11);
const NESTED_LIST: NodeId = NodeId(12);
const OPTION: NodeId = NodeId(13);
const PLAIN_LIST: NodeId = NodeId(14);
const LIST_ITEM: NodeId = NodeId(15);

fn tree_item(level: Option<usize>, expanded: Option<bool>) -> Node {
    let mut node = Node::new(Role::TreeItem);
    if let Some(level) = level {
        node.set_level(level);
    }
    if let Some(expanded) = expanded {
        node.set_expanded(expanded);
    }
    node
}

fn group_row(expanded: bool) -> Node {
    let mut node = tree_item(Some(1), Some(expanded));
    node.set_children(vec![MEMBER]);
    node
}

fn collapsed_group_row(expanded: bool) -> Node {
    let mut node = tree_item(Some(2), Some(expanded));
    node.set_children(vec![COLLAPSED_MEMBER]);
    node
}

/// A member row, which its application hides while its Group is collapsed.
fn member_row(hidden: bool) -> Node {
    let mut node = tree_item(Some(3), None);
    if hidden {
        node.set_hidden();
    }
    node
}

fn expandable(role: Role, expanded: bool) -> Node {
    let mut node = Node::new(role);
    node.set_expanded(expanded);
    node
}

struct InitialTree;

impl ActivationHandler for InitialTree {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let mut root = Node::new(Role::Window);
        root.set_children(vec![TREE, COMBO_BOX, MENU_BUTTON, TOGGLE, GROUP_LABEL]);
        let mut tree = Node::new(Role::Tree);
        tree.set_children(vec![GROUP, COLLAPSED_GROUP, UNLEVELED, OVERSIZED]);
        let mut unleveled = tree_item(None, None);
        unleveled.set_children(vec![NESTED_LIST, PLAIN_LIST]);
        let mut nested_list = Node::new(Role::ListBox);
        nested_list.set_children(vec![OPTION]);
        let mut plain_list = Node::new(Role::List);
        plain_list.set_children(vec![LIST_ITEM]);
        let mut toggle = expandable(Role::Button, true);
        toggle.set_toggled(Toggled::True);
        Some(TreeUpdate {
            nodes: vec![
                (ROOT, root),
                (TREE, tree),
                (GROUP, group_row(true)),
                (MEMBER, tree_item(Some(2), None)),
                (COLLAPSED_GROUP, collapsed_group_row(false)),
                (COLLAPSED_MEMBER, member_row(true)),
                (UNLEVELED, unleveled),
                (NESTED_LIST, nested_list),
                (OPTION, Node::new(Role::ListBoxOption)),
                (PLAIN_LIST, plain_list),
                (LIST_ITEM, Node::new(Role::ListItem)),
                (OVERSIZED, tree_item(Some(usize::MAX), Some(true))),
                (COMBO_BOX, expandable(Role::ComboBox, true)),
                (MENU_BUTTON, expandable(Role::Button, false)),
                (TOGGLE, toggle),
                (GROUP_LABEL, expandable(Role::Group, true)),
            ],
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: ROOT,
        })
    }
}

struct NoActions;

impl ActionHandler for NoActions {
    fn do_action(&mut self, _: ActionRequest) {}
}

fn children(element: &NSObject) -> Vec<Id<NSObject>> {
    let children: Id<NSArray<NSObject>> = unsafe { msg_send_id![element, accessibilityChildren] };
    children.to_vec_retained()
}

fn outline_rows(element: &NSObject) -> Vec<*const NSObject> {
    let rows: Id<NSArray<NSObject>> = unsafe { msg_send_id![element, accessibilityRows] };
    rows.to_vec_retained().iter().map(Id::as_ptr).collect()
}

fn allows(element: &NSObject, selector: Sel) -> bool {
    unsafe { msg_send![element, isAccessibilitySelectorAllowed: selector] }
}

fn allows_disclosed(element: &NSObject) -> bool {
    allows(element, sel!(isAccessibilityDisclosed))
}

fn allows_level(element: &NSObject) -> bool {
    allows(element, sel!(accessibilityDisclosureLevel))
}

fn is_disclosed(element: &NSObject) -> bool {
    unsafe { msg_send![element, isAccessibilityDisclosed] }
}

fn disclosure_level(element: &NSObject) -> NSInteger {
    unsafe { msg_send![element, accessibilityDisclosureLevel] }
}

fn allows_expanded(element: &NSObject) -> bool {
    allows(element, sel!(isAccessibilityExpanded))
}

fn is_expanded(element: &NSObject) -> bool {
    unsafe { msg_send![element, isAccessibilityExpanded] }
}

fn main() {
    let mtm = MainThreadMarker::new().expect("the test runs on the main thread");
    let _application = NSApplication::sharedApplication(mtm);
    let view = unsafe { NSView::initWithFrame(mtm.alloc(), NSRect::default()) };
    let mut adapter = unsafe { Adapter::new(Id::as_ptr(&view) as *mut c_void, true, NoActions) };
    let roots = adapter.view_children(&mut InitialTree);
    let roots = unsafe { Id::retain(roots) }
        .expect("the adapter returns its root elements")
        .to_vec_retained();
    assert_eq!(roots.len(), 1);
    let elements = children(&roots[0]);
    let [tree, combo_box, menu_button, toggle, group_label] = elements.as_slice() else {
        panic!(
            "the window presents five children, found {}",
            elements.len()
        );
    };
    let rows = children(tree);
    let [group, collapsed_group, unleveled, oversized] = rows.as_slice() else {
        panic!("the tree presents four rows, found {}", rows.len());
    };
    let members = children(group);
    let [member] = members.as_slice() else {
        panic!("the group presents one member, found {}", members.len());
    };
    assert_eq!(
        children(collapsed_group).len(),
        0,
        "the hidden member is not presented"
    );

    // The outline's children stay hierarchical, while its rows list every presented row in
    // tree order, as in WebKit. The nested list box lists its own option, and the item of a
    // plain list inside a row is not a row.
    assert_eq!(
        outline_rows(tree),
        [group, member, collapsed_group, unleveled, oversized].map(Id::as_ptr)
    );

    assert!(allows_disclosed(group));
    assert!(allows_level(group));
    assert!(is_disclosed(group));
    assert_eq!(
        disclosure_level(group),
        0,
        "AppKit counts AccessKit's first level from zero"
    );
    assert!(
        !allows_expanded(group),
        "rows publish disclosure, not expansion"
    );

    assert!(allows_disclosed(collapsed_group));
    assert!(allows_level(collapsed_group));
    assert!(!is_disclosed(collapsed_group));
    assert_eq!(disclosure_level(collapsed_group), 1);

    assert!(
        allows_level(member),
        "every row with a level reports it, as in AppKit's outline views"
    );
    assert_eq!(disclosure_level(member), 1);
    assert!(
        !allows_disclosed(member),
        "a row without an expanded state has no disclosure state"
    );
    assert!(!is_disclosed(member));
    assert!(!allows_expanded(member));

    assert!(!allows_disclosed(unleveled));
    assert!(
        !allows_level(unleveled),
        "a row without a level reports none"
    );
    assert!(!allows_expanded(unleveled));

    assert!(
        !allows_level(oversized),
        "a level AppKit cannot represent is omitted"
    );
    assert!(allows_disclosed(oversized));

    assert!(allows_expanded(combo_box));
    assert!(is_expanded(combo_box));
    assert!(
        !allows_disclosed(combo_box) && !allows_level(combo_box),
        "only rows publish disclosure"
    );
    assert!(allows_expanded(menu_button));
    assert!(!is_expanded(menu_button));
    assert!(
        !allows_expanded(toggle),
        "a toggle button is published as a checkbox"
    );
    assert!(
        !allows_expanded(group_label),
        "AppKit defines no expanded state for a group"
    );

    // The event generator's unit tests check the notifications this update queues.
    adapter
        .update_if_active(|| TreeUpdate {
            nodes: vec![
                (GROUP, group_row(false)),
                (MEMBER, {
                    let mut node = tree_item(Some(2), None);
                    node.set_hidden();
                    node
                }),
                (COLLAPSED_GROUP, collapsed_group_row(true)),
                (COLLAPSED_MEMBER, member_row(false)),
                (COMBO_BOX, expandable(Role::ComboBox, false)),
            ],
            tree: None,
            tree_id: TreeId::ROOT,
            focus: ROOT,
        })
        .expect("the active adapter returns events")
        .raise();
    assert!(!is_disclosed(group));
    assert!(is_disclosed(collapsed_group));
    assert!(!is_expanded(combo_box));
    let revealed = children(collapsed_group);
    let [revealed] = revealed.as_slice() else {
        panic!("the expanded Group presents its member");
    };
    assert_eq!(
        outline_rows(tree),
        [group, collapsed_group, revealed, unleveled, oversized].map(Id::as_ptr),
        "the outline's rows follow the members its application presents"
    );
    println!("disclosure_state: ok");
}
