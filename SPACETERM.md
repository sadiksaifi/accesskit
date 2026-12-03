# SpaceTerm fork

SpaceTerm uses this AccessKit fork to preserve Terminal caret geometry, complete word boundaries,
bounded AT-SPI text events, and efficient sparse text updates, and to attach host-owned macOS
accessibility elements to AccessKit nodes. Cargo pins the core, consumer, AT-SPI translation, Unix
adapter, and macOS adapter crates to an immutable `spaceterm-YYYY-MM-DD` tag at
`https://github.com/sadiksaifi/accesskit`. Another release on the same date adds `.1`, `.2`, and so on.
Never move or delete a published tag.

## Upstream base

The initial upstream base is `c88605b96d04431f9c3c792464a0f2f253480e94`
(`chore: release main (#735)`, 2026-07-14): `accesskit` 0.24.1 in `common/`,
`accesskit_consumer` 0.38.0 in `consumer/`, and `accesskit_atspi_common` 0.19.1 in
`platforms/atspi-common/`.

The patches were ported from SpaceTerm's `feat/linux-support` commit
`131851ca9792d33c4fcf7fd901ea3ed2ab4288af`. Source trees were compared with the retained copies
before their removal. Upstream workspace manifests are retained, with a `serde_json` test
dependency for the core's serialization regressions.

## Patches

- `1f47948` `feat(text): support terminal caret geometry and wide word boundaries`
- `66b7c2d` `fix(atspi): preserve terminal caret geometry and bound text events`
- `4a27c32` `perf(text): retain incremental indexes for sparse terminal updates`
- `4adf345` `test(text): import the vector macro for default feature builds`
- `03cb816` `feat(macos): attach host-owned native elements to nodes`
- `fix(macos): publish headings with the AXHeading role`
- `feat(macos): show context menus through AXShowMenu`
- `feat(macos): publish the contents on each side of a splitter`
- `feat(macos): publish disclosure state for expandable nodes`
- `fix(macos): announce disclosure changes only between presented states`
- `fix(macos): list nested outline rows and keep row counts within their container`
- `fix(atspi): publish the application root before registry embedding`
- `fix(atspi): start the method dispatcher before registry embedding`
- `fix(atspi): treat a new tab list's or tree's selection as initial, not changed`
- `fix(atspi): keep navigation selection notifications within keyboard focus`
- `fix(atspi): refresh cached interfaces when terminal text becomes available`

The context menu patch implements `accessibilityPerformShowMenu` and allows the selector only
when the node supports `Action::ShowContextMenu` under the adapter's filter. AppKit discovers
`AXShowMenu` through this selector, just as it discovers `AXPress` and `AXPick`; the legacy
`accessibilityActionNames` method continues to list only actions without modern selectors.
The `show_menu` integration test runs on the main thread and checks Tab and Row action requests,
unsupported nodes, and child action support inherited through a filtered container.

The splitter patch publishes `AXPreviousContents` and `AXNextContents` for an oriented splitter,
as AppKit's split view does. VoiceOver announces a splitter whose previous contents are empty as
collapsed. The contents are the splitter's filtered siblings that face it across the split and lie
wholly on one side along its axis; other splitters lie on neither side. A splitter's value is its
position from the leading edge, as in AppKit, so a splitter at zero has no previous contents. The
`splitter_contents` integration test checks both orientations, a filtered container, a sibling
spanning the split, a splitter at zero, and nodes without contents on the main thread.

The disclosure patches publish `AXDisclosing` for a tree item or row with an expanded state and
`AXExpanded` for a combo box, disclosure triangle, or untoggled button with one. Every tree item or
row with a level publishes `AXDisclosureLevel`, as each row of AppKit's outline view does, so
VoiceOver conveys the hierarchy of rows that cannot expand. Each selector is allowed only when its
state or a representable level is present. AccessKit levels start at one, as ARIA's `aria-level`,
Chromium, and SpaceTerm count them, and AppKit's disclosure levels start at zero, so the first level
is published as zero. A level beyond `NSInteger` is omitted.

A change between two presented states posts `AXRowExpanded` or `AXRowCollapsed` on the row, or
`AXExpandedChanged` on an expandable control. The SDK declares `AXExpandedChanged` in
`AXWebConstants.h`, and WebKit and Chromium post it for controls other than rows. A node that only
now becomes presented, and a created or removed node, posts no change. AppKit delivers a row's
notification to observers of its accessibility parent. A nested row's parent is the row containing
it, while `NSOutlineView` makes the outline the parent of every row, so an observer of the outline
alone misses a nested row's notification. As in WebKit, the adapter also posts
`AXRowCountChanged` on the outline, once per update, and the outline's `AXRows` and
`AXSelectedRows` list every presented row in tree order, nested rows included, so the observer finds
the changed row. Its `AXChildren` stay hierarchical. Rows inside a collapsed parent appear only if
the application presents them. A nested container with selectable children lists its own rows. The
row count change goes only to an outline that is the row's nearest such container, so a row in a
grid inside a tree item notifies only itself. SpaceTerm's Workspace Group rows and their members
are siblings directly under the sidebar tree, so its outline rows are unchanged. The event
generator's unit tests check each queued notification's name, target, and count, including updates
that change another property and keep the expanded state. The `disclosure_state` integration test
checks the states, selectors, levels, and outline rows on the main thread, including a row without
either state or level and an oversized level.

The heading patch changes `Role::Heading` from `Heading` to `AXHeading` so VoiceOver can
recognize headings. `Role::DocSubtitle` already maps to `AXHeading` in the role table and
remains unchanged. The `heading_roles` integration test checks both roles through the macOS
accessibility interface on the main thread.

The initial selection patch stops `object:selection-changed` for a tab list, tree, or tree grid
added in the same update. Orca handles a selection change by moving its focus to the selected item.
When SpaceTerm published its tab list and Workspace tree at window creation, Orca could process that
event after the Terminal's focus event, leave the Terminal, and drop its text events. A tab list or
tree shows the current location, so its selection on arrival is state, not a change. Menus and list
boxes still announce the selection they open with, because they open for the person to choose from
and Orca presents that item through the event. Existing navigation containers emit selection changes
only while keyboard focus is inside them. Their selected state remains queryable when focus moves
elsewhere. This also prevents creating or selecting a Workspace from moving Orca out of the Terminal
after the application's focus event. The adapter's selection tests cover each case.

The interface cache patch refreshes an existing AT-SPI cache entry when its supported interfaces
change. A server Terminal can appear before its first text run. Without the refresh, Orca retains
the initial interface list and cannot query its caret or echo typed characters after Text becomes
available. The adapter regression checks Text appearing and disappearing on the same Terminal.

The `alloc::vec` patch adds an import required by the shared-children test when the core
builds without its optional standard-library features. It was also applied to the retained copy
before the final source comparison. Every retained patch test is included.

## Updating

1. Fetch upstream main from `https://github.com/AccessKit/accesskit` and rebase `spaceterm` onto it.
   Review the patches against upstream changes and update the upstream base above.
2. Run the validation below, then commit source and documentation changes with Conventional Commits.
3. Create an annotated tag with `git tag -a <tag> -m 'SpaceTerm AccessKit <tag>'`, using the date
   scheme above. Push the fork branch and new tag to `sadiksaifi/accesskit`.
4. In SpaceTerm, disable any local AccessKit override and update all five `[patch.crates-io]`
   entries to the published tag. Refresh the lockfile with
   `mise exec -- cargo update -p accesskit -p accesskit_consumer -p accesskit_atspi_common -p accesskit_macos -p accesskit_unix`.
5. Run `mise run check`, `mise run lint:rust`, `mise run fmt`, `mise run test accesskit`, and
   `mise run test accessibility`. Commit the manifest and lockfile together.

## Local development

In SpaceTerm, `mise run accesskit:local /path/to/accesskit` adds an owned `[patch.crates-io]`
block to `.cargo/config.toml`, overriding the pinned Git sources for all five crates without
fetching the fork. `mise run accesskit:pinned` removes only that block and resolves the published
tag again. Keep the local configuration addition and any local lockfile changes uncommitted.
SpaceTerm's existing environment and local GPUI configuration are preserved.

## Validation

Use SpaceTerm's Rust toolchain and an external target directory. The macOS adapter checks run on
macOS only; its `native_children` test opens an AppKit window on the main thread:

```sh
export CARGO_TARGET_DIR=/home/sdk/.worktrees/accesskit-target
mise exec rust@1.98.1 -- cargo test -p accesskit -p accesskit_consumer -p accesskit_atspi_common
mise exec rust@1.98.1 -- cargo test -p accesskit_unix
mise exec rust@1.98.1 -- cargo test -p accesskit_unix --no-default-features --features tokio
mise exec rust@1.98.1 -- cargo test -p accesskit -p accesskit_consumer -p accesskit_atspi_common --features accesskit/serde,accesskit/schemars
mise exec rust@1.98.1 -- cargo clippy -p accesskit -p accesskit_consumer -p accesskit_atspi_common --all-targets -- -D warnings
mise exec rust@1.98.1 -- cargo clippy -p accesskit -p accesskit_consumer -p accesskit_atspi_common --all-targets --features accesskit/serde,accesskit/schemars,accesskit/enumn,accesskit_atspi_common/simplified-api -- -D warnings
mise exec rust@1.98.1 -- cargo test -p accesskit_macos
mise exec rust@1.98.1 -- cargo clippy -p accesskit_macos --all-targets -- -D warnings
mise exec rust@1.98.1 -- cargo fmt --all -- --check
```

All-feature test and Clippy checks additionally need a Python development library for the
optional PyO3 bindings. Set `PYO3_PYTHON` to an interpreter with its matching shared library;
set the runtime library search path if that interpreter is installed outside the system prefix.
Generated files and build outputs must remain uncommitted.
