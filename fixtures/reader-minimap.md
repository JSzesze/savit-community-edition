# Reading a place, not a wall of text

A useful overview lets you recognize where you are before you read a word.

## Start with the shape

An article has a beginning, a middle, and an end. Its title introduces the idea; the body develops it; references point beyond it. A map should preserve those relationships. The space between two sections matters just as much as the length of a paragraph, because that space is often what lets a reader recognize a place they have already visited.

Some paragraphs are short.

Others need enough room to connect an observation to an example. Imagine returning to a saved essay a week after reading it. You may remember a small list beneath a heading, a quotation halfway down the page, or the compact table near the end. Those shapes give you landmarks even when you cannot remember the exact words. A faithful overview keeps the landmarks in the same order and at the same relative positions as the document.

### A few distinct landmarks

- A short list item.
- A longer item that wraps to another line and keeps the indentation of the list visible in the overview.
- One final thought.

> A map is useful when you can recognize the place it describes.
>
> The shape of this quotation should remain different from the paragraphs around it.

## Leave room for the gaps

Whitespace is part of the document. A heading sits above its paragraph. A quotation has a little room around it. A code example may interrupt a page of prose with a compact, straight-edged block. Flattening those differences into equally spaced stripes removes the very information an overview is supposed to communicate.

The overview also needs to distinguish the document's header from its content. A title can span several lines. Metadata may fit on one. An overview card, cover image, or content control can occupy space above the first paragraph. Those elements belong on the map, but they should not be mistaken for the argument itself.

### A small example

```rust
fn reading_progress(offset: f32, maximum: f32) -> f32 {
    if maximum <= 0.0 {
        return 0.0;
    }
    (offset / maximum).clamp(0.0, 1.0)
}
```

Notice the ragged right edge of the example: its lines do not all stop at the same place.

## Compare a few ways of finding your place

| Landmark | What it tells you | Where it belongs |
| --- | --- | --- |
| Title and overview | The source you opened | Header |
| Paragraphs and headings | The argument and its sections | Content |
| Saved passages | Something you marked to revisit | At the original passage |
| References | A path to other sources | Links |

The outline of the visible viewport should move through this structure. Clicking in a distant section should take you there. Dragging should remain direct, with the document following your movement, and the percentage should help you judge how much remains.

That percentage describes the scrollable page. The region under the pointer describes the kind of place you are visiting. Both are useful, but they answer different questions.

## Follow the references

The document ends here. The related links below it are a separate region, with their own spacing and line lengths. Expanding or collapsing that region should change the map to match the page you can actually scroll through.

For more on readable documents, see W3C’s guides to [headings](https://www.w3.org/WAI/tutorials/page-structure/headings/), [tables](https://www.w3.org/WAI/tutorials/tables/), [text spacing](https://www.w3.org/WAI/WCAG22/Understanding/text-spacing.html), [reflow](https://www.w3.org/WAI/WCAG22/Understanding/reflow.html), and [link purpose](https://www.w3.org/WAI/WCAG22/Understanding/link-purpose-in-context.html). The [CommonMark specification](https://spec.commonmark.org/) explains Markdown headings, lists, quotations, and links.
