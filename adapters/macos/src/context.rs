// Copyright 2022 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

use crate::node::PlatformNode;
use accesskit::{ActionHandler, ActionRequest, NodeId, TreeId};
use accesskit_consumer::{FullNodeId, NodeRef, Tree};
use hashbrown::HashMap;
use objc2::{
    msg_send,
    rc::{Id, WeakId},
    sel,
};
use objc2_app_kit::*;
use objc2_foundation::{MainThreadMarker, NSObject, NSObjectProtocol};
use std::fmt::Debug;
use std::{cell::RefCell, rc::Rc};

pub(crate) trait ActionHandlerNoMut {
    fn do_action(&self, request: ActionRequest);
}

pub(crate) struct ActionHandlerWrapper<H: ActionHandler>(RefCell<H>);

impl<H: 'static + ActionHandler> ActionHandlerWrapper<H> {
    pub(crate) fn new(inner: H) -> Self {
        Self(RefCell::new(inner))
    }
}

impl<H: ActionHandler> ActionHandlerNoMut for ActionHandlerWrapper<H> {
    fn do_action(&self, request: ActionRequest) {
        self.0.borrow_mut().do_action(request)
    }
}

/// Host-owned NSAccessibility elements presented as the trailing children of root-tree nodes.
pub(crate) type NativeChildren = Rc<RefCell<HashMap<NodeId, Vec<Id<NSObject>>>>>;

pub(crate) struct Context {
    pub(crate) view: WeakId<NSView>,
    pub(crate) tree: RefCell<Tree>,
    pub(crate) action_handler: Rc<dyn ActionHandlerNoMut>,
    platform_nodes: RefCell<HashMap<FullNodeId, Id<PlatformNode>>>,
    native_children: NativeChildren,
    pub(crate) mtm: MainThreadMarker,
}

impl Debug for Context {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Context")
            .field("view", &self.view)
            .field("tree", &self.tree)
            .field("action_handler", &"ActionHandler")
            .field("platform_nodes", &self.platform_nodes)
            .field("native_children", &self.native_children)
            .field("mtm", &self.mtm)
            .finish()
    }
}

impl Context {
    pub(crate) fn new(
        view: WeakId<NSView>,
        tree: Tree,
        action_handler: Rc<dyn ActionHandlerNoMut>,
        native_children: NativeChildren,
        mtm: MainThreadMarker,
    ) -> Rc<Self> {
        Rc::new(Self {
            view,
            tree: RefCell::new(tree),
            action_handler,
            platform_nodes: RefCell::new(HashMap::new()),
            native_children,
            mtm,
        })
    }

    /// Returns the host-owned elements attached to `node`, in presentation order, after
    /// making `node` their accessibility parent.
    ///
    /// Every query that presents an element binds it here, so an element attached before
    /// activation, or before its node existed, reports the node that presents it.
    pub(crate) fn native_children(self: &Rc<Self>, node: &NodeRef) -> Vec<Id<NSObject>> {
        let elements = match node.locate() {
            (local_id, TreeId::ROOT) => self
                .native_children
                .borrow()
                .get(&local_id)
                .cloned()
                .unwrap_or_default(),
            _ => return Vec::new(),
        };
        self.bind_native_children(node.id(), &elements);
        elements
    }

    /// Makes the platform node for `id` the accessibility parent of each element, sending the
    /// setter only to an element whose parent differs.
    pub(crate) fn bind_native_children(self: &Rc<Self>, id: FullNodeId, elements: &[Id<NSObject>]) {
        if elements.is_empty() {
            return;
        }
        let parent = self.get_or_create_platform_node(id);
        let parent_pointer = Id::as_ptr(&parent).cast::<NSObject>();
        for element in elements {
            if !element.respondsToSelector(sel!(setAccessibilityParent:)) {
                continue;
            }
            if element.respondsToSelector(sel!(accessibilityParent)) {
                let current: *const NSObject =
                    unsafe { msg_send![&**element, accessibilityParent] };
                if std::ptr::eq(current, parent_pointer) {
                    continue;
                }
            }
            let _: () = unsafe { msg_send![&**element, setAccessibilityParent: &*parent] };
        }
    }

    pub(crate) fn get_or_create_platform_node(self: &Rc<Self>, id: FullNodeId) -> Id<PlatformNode> {
        let mut platform_nodes = self.platform_nodes.borrow_mut();
        if let Some(result) = platform_nodes.get(&id) {
            return result.clone();
        }

        let result = PlatformNode::new(Rc::downgrade(self), id);
        platform_nodes.insert(id, result.clone());
        result
    }

    pub(crate) fn remove_platform_node(&self, id: FullNodeId) -> Option<Id<PlatformNode>> {
        let mut platform_nodes = self.platform_nodes.borrow_mut();
        platform_nodes.remove(&id)
    }

    pub(crate) fn do_action(&self, request: ActionRequest) {
        self.action_handler.do_action(request);
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        let platform_nodes = self.platform_nodes.borrow();
        for platform_node in platform_nodes.values() {
            unsafe {
                NSAccessibilityPostNotification(
                    platform_node,
                    NSAccessibilityUIElementDestroyedNotification,
                )
            };
        }
    }
}
