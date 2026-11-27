# Vendored Rune

Savit Offline uses [Rune](rune/README.md) and [Rune Kit](rune-kit/README.md) from the
same [upstream revision](https://github.com/anomalyco/rune/tree/9bdde7d04f7cd988f284a275b179072dabb0b7e8)
as its other Rune crates. The [Cargo manifest](../Cargo.toml) patches both packages to use these local copies so all consumers share the same runtime types. Each copy includes its MIT license ([Rune](rune/LICENSE), [Rune Kit](rune-kit/LICENSE)).

Local changes:

- Public `TextRangeAnchor` exposes authored UTF-8 bytes, text-node identity, and
  native shaped line boxes. `Runtime::text_range_anchor` queries those boxes.
- `El::on_link_hover` observes descendant link spans without extra wrapper nodes.
  `LinkHover` supplies the shared anchor and the particular wrapped line hit.
- Pointer, layout, and scroll reconciliation dismiss stale ranges. Layout cannot
  summon another preview under a stationary pointer; presses suppress hover.
- Handler identity participates in memo reconciliation, just like existing handlers.
- `El::hover_held` keeps an open menu's owner on its existing hover track and
  hover-change feedback, including gallery lift and glow. It does not alter hit
  testing, focus or modal input isolation; normal hover resumes on release.
- `El::virtual_row_estimates` supplies per-row pre-layout height hints for mixed
  header/item lists. Measured heights retain priority while their hint stays the
  same; a changed valid hint invalidates the old metric. Invalid hints use the
  original scalar estimate. This preserves cold saved offsets without
  eagerly building every row.
- `Tx::follow_matched_progress` and `El::flight_opacity` let other views follow
  a shared element's actual travel. Progress carries through reversal and resize,
  and unmatched or Reduce Motion routes use ordinary presence.
- `El::matched_surface` carries a laid-out pane inside the moving frame. On
  return it keeps the outgoing pane until the destination tile lands.
- The standalone Cargo manifest spells out upstream workspace inheritance and pins
  sibling dependencies to that same upstream revision.

Application integration tests in [`src/text_range_tests.rs`](../src/text_range_tests.rs) exercise real Unicode
shaping, wrapped link hit testing, normal clicks, pointer leave, and scrolling.
Keep this extension narrow and replace the patch when upstream offers these APIs.

## Annotation selection and picking

`rune-kit/` retains production source from the same pinned upstream revision, with its MIT license. `markdown::selection_source_range` reverses the existing parser source maps for native selections (UTF-8 bytes, nested blocks, entities, and formatted text). It supports the default stable block keys and rejects foreign/unsupported leaves rather than searching for a matching quote. Markdown highlight painting and scroll keys remain upstream APIs.

The Rune patch also adds opt-in `Pick::highlights(true)`: hit testing returns a painted mark key using actual native glyph line boxes, preserving normal clipping/overlay precedence. Default picking, direct links, text selection, and right-click Copy behavior are unchanged. App annotation tests exercise source mapping and exact picking.

`SelectedText::authored_range()` projects native shaped offsets back through text-case conversion and only the direction marks inserted by `El::isolate`. Its existing `range()` remains in native coordinates for line boxes. The Markdown mapper uses authored offsets; generated bidi marks are tracked separately from other uncopied bytes so inline-code padding and author-written direction controls are preserved. Regression tests cover formatted paragraphs containing numbers, selections after those numbers, both drag directions, double/triple clicks, and a large preceding hero.

## Passage lens placement and dismissal

`El::anchor_bounds([x, y, width, height])` lets native anchored overlays flip and
shift within a reader viewport using their measured first-frame and growing
size. The same bounds apply to layout, presentation and fit; ordinary anchored
overlays retain window bounds. `El::on_pointer_down_capture` observes primary
presses before target callbacks without entering hit testing or taking the
control's press, native text selection or drag. Its identity participates in
memo reconciliation. Savit uses it only while a passage lens is open, with live
drawn bounds for click-away commits. Application tests exercise typing, saving,
selection through dismissal, and growing editors at both reader edges.

## Shared control surfaces

Rune Kit popovers, select listboxes, dialogs, and menus share its `popover::raised`
recipe. Savit supplies the same radius, background, half-point edge, and elevation
as its floating panels through the resolved Kit tokens. App code no longer adds
a separate glass material over these controls. The segmented control retains its
native radio/focus/selection behavior with an inset indicator and quieter track.
Native application tests cover chrome consistency, keyboard dismissal, selected
tags, editing, and the production link-capture dialog.

## Owned-story editor focus in headless tests

`Runtime::open_playground` validates story/variant names without changing the old
owned state, then queues the same `OpenAt` request used by the UI. This lets the
existing focus teardown reach the old story's text editor before its state is
replaced. Composer interaction tests exercise variant changes with bound inputs;
the full playground inventory covers transitions between state types.
