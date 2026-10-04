// Copyright 2022 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

use accesskit::{Color, Point, Rect};
use accesskit_consumer::{NodeRef, TextPosition, TextRange};
use objc2::encode::{Encoding, RefEncode};
use objc2::{msg_send, rc::Id, runtime::AnyObject};
use objc2_app_kit::*;
use objc2_foundation::{NSPoint, NSRange, NSRect, NSSize};

pub(crate) fn from_ns_range<'a>(node: &'a NodeRef<'a>, ns_range: NSRange) -> Option<TextRange<'a>> {
    if ns_range.length == 0 && node.data().text_caret_bounds().is_some() {
        if let Some(focus) = node.text_selection_focus() {
            if focus.to_global_utf16_index() == ns_range.location {
                // An index at a run boundary resolves to the next run and loses the caret's
                // run, as at a soft wrap. Keep it so explicit caret geometry stays reachable.
                return Some(focus.to_degenerate_range());
            }
        }
    }
    let pos = node.text_position_from_global_utf16_index(ns_range.location)?;
    let mut range = pos.to_degenerate_range();
    if ns_range.length > 0 {
        let end =
            node.text_position_from_global_utf16_index(ns_range.location + ns_range.length)?;
        range.set_end(end);
    }
    Some(range)
}

pub(crate) fn to_ns_range(range: &TextRange) -> NSRange {
    let start = range.start().to_global_utf16_index();
    let end = range.end().to_global_utf16_index();
    NSRange::from(start..end)
}

pub(crate) fn to_ns_range_for_character(pos: &TextPosition) -> NSRange {
    let mut range = pos.to_degenerate_range();
    if !pos.is_document_end() {
        range.set_end(pos.forward_to_character_end());
    }
    to_ns_range(&range)
}

pub(crate) fn from_ns_point(view: &NSView, node: &NodeRef, point: NSPoint) -> Point {
    let window = view.window().unwrap();
    let point = window.convertPointFromScreen(point);
    let point = view.convertPoint_fromView(point, None);
    // AccessKit coordinates are in physical (DPI-dependent) pixels, but
    // macOS provides logical (DPI-independent) coordinates here.
    let factor = window.backingScaleFactor();
    let point = Point::new(
        point.x * factor,
        if view.isFlipped() {
            point.y * factor
        } else {
            let view_bounds = view.bounds();
            (view_bounds.size.height - point.y) * factor
        },
    );
    node.transform().inverse() * point
}

pub(crate) fn to_ns_rect(view: &NSView, rect: Rect) -> NSRect {
    let window = view.window().unwrap();
    // AccessKit coordinates are in physical (DPI-dependent)
    // pixels, but macOS expects logical (DPI-independent)
    // coordinates here.
    let factor = window.backingScaleFactor();
    let rect = NSRect {
        origin: NSPoint {
            x: rect.x0 / factor,
            y: if view.isFlipped() {
                rect.y0 / factor
            } else {
                let view_bounds = view.bounds();
                view_bounds.size.height - rect.y1 / factor
            },
        },
        size: NSSize {
            width: rect.width() / factor,
            height: rect.height() / factor,
        },
    };
    let rect = view.convertRect_toView(rect, None);
    let window = view.window().unwrap();
    window.convertRectToScreen(rect)
}

fn color_channel_to_f64(channel: u8) -> f64 {
    (channel as f64) / 255.0
}

// TODO: can be removed after updating objc2 to 0.6 which has proper `CGColor` support
#[repr(C)]
struct CGColor {
    _private: [u8; 0],
}

unsafe impl RefEncode for CGColor {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGColor", &[]));
}

pub(crate) fn to_color_attribute(color: Color) -> Id<AnyObject> {
    let ns_color = unsafe {
        NSColor::colorWithSRGBRed_green_blue_alpha(
            color_channel_to_f64(color.red),
            color_channel_to_f64(color.green),
            color_channel_to_f64(color.blue),
            color_channel_to_f64(color.alpha),
        )
    };
    let cg_color: *const CGColor = unsafe { msg_send![&ns_color, CGColor] };
    unsafe { Id::retain(cg_color as *mut AnyObject).unwrap() }
}

#[cfg(test)]
mod tests {
    use super::from_ns_range;
    use accesskit::{
        Node, NodeId, Rect, Role, TextDirection, TextPosition, TextSelection, TreeId, TreeInfo,
        TreeUpdate,
    };
    use accesskit_consumer::Tree;
    use objc2_foundation::NSRange;

    const TERMINAL: NodeId = NodeId(1);
    const FIRST_LINE: NodeId = NodeId(2);
    const SECOND_LINE: NodeId = NodeId(3);
    const CARET: Rect = Rect {
        x0: 40.0,
        y0: 0.0,
        x1: 40.0,
        y1: 20.0,
    };

    fn run(value: &str, y: f64) -> Node {
        let mut run = Node::new(Role::TextRun);
        run.set_value(value);
        run.set_character_lengths([1, 1, 1]);
        run.set_bounds(Rect::new(10.0, y, 40.0, y + 20.0));
        run.set_text_direction(TextDirection::LeftToRight);
        run.set_character_positions([0.0, 10.0, 20.0]);
        run.set_character_widths([10.0; 3]);
        run
    }

    /// A terminal whose caret sits at the end of its first line, before a soft wrap.
    fn tree(explicit_caret: bool) -> Tree {
        let mut window = Node::new(Role::Window);
        window.set_children([TERMINAL]);
        let mut terminal = Node::new(Role::Terminal);
        terminal.set_children([FIRST_LINE, SECOND_LINE]);
        let caret = TextPosition {
            node: FIRST_LINE,
            character_index: 3,
        };
        terminal.set_text_selection(TextSelection {
            anchor: caret,
            focus: caret,
        });
        if explicit_caret {
            terminal.set_text_caret_bounds(CARET);
        }
        Tree::new(
            TreeUpdate {
                nodes: vec![
                    (NodeId(0), window),
                    (TERMINAL, terminal),
                    (FIRST_LINE, run("abc", 0.0)),
                    (SECOND_LINE, run("def", 20.0)),
                ],
                tree: Some(TreeInfo::new(NodeId(0))),
                tree_id: TreeId::ROOT,
                focus: TERMINAL,
            },
            true,
        )
    }

    fn bounds(tree: &Tree, location: usize, length: usize) -> Vec<Rect> {
        let state = tree.state();
        let terminal = state.node_by_tree_local_id(TERMINAL, TreeId::ROOT).unwrap();
        from_ns_range(&terminal, NSRange::new(location, length))
            .unwrap()
            .bounding_boxes()
    }

    #[test]
    fn insertion_point_at_a_soft_wrap_keeps_explicit_caret_geometry() {
        let tree = tree(true);
        assert_eq!(bounds(&tree, 3, 0), vec![CARET]);
        // Other insertion points and a character at the caret keep character geometry.
        assert_eq!(bounds(&tree, 1, 0), vec![Rect::new(20.0, 0.0, 20.0, 20.0)]);
        assert_eq!(bounds(&tree, 3, 1), vec![Rect::new(10.0, 20.0, 20.0, 40.0)]);
    }

    #[test]
    fn insertion_point_at_a_soft_wrap_without_caret_geometry_starts_the_next_line() {
        let tree = tree(false);
        assert_eq!(bounds(&tree, 3, 0), vec![Rect::new(10.0, 20.0, 10.0, 40.0)]);
    }
}
