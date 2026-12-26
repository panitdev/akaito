# Shared browser UI

Use the workspace shell's `.product` ancestor. Import
[shared.tsx](../web/src/product/shared.tsx) for the components and their
[scoped styles](../web/src/product/shared.css). The shell sets the viewport
height and columns. Keep the account screens outside this scope.

## Components

- `Page` renders the `main`, scrolling page, title and mobile navigation
  button. Pass `title`, `onMenu`, optional `actions` and the page children.
  Use `MenuButton` with the same `onMenu` callback in a pane's `.bar`.
- `ActorMark` takes `actor` with `kind`, `name` and `department_id`. Use
  `small` for 20 px instead of 28 px. Always show the name beside the mark
  and include the role at first appearance in a thread.
- `StatusGlyph` takes a display `status`. Use `decorative` when the same
  status is written beside it. Only `running` animates.
- `IssueCard` takes `workspaceId`, `issue`, optional `current` and an optional
  plain-text progress `hint` that defaults to the status. The link announces
  the opener and worker. Show the opener visibly in issue detail.
- `MentionText` takes a message's `body` and `mentions`. Preserve whitespace
  on the parent. It renders plain text and current names with `mentionParts`.

## Labels

[labels.ts](../web/src/product/labels.ts) uses the current UI language.
Use `issueState(issue)` for card and list grouping. Outstanding attempts,
including unknown ones, take precedence. After an attempt ends, the issue
status wins unless it is still in progress. Use `issue.status` directly in
the issue status menu. Pass `runState(run.status)` for an attempt to
distinguish a stopped run from a canceled issue. All three are valid
inputs to `statusLabel` and `StatusGlyph`.

Use `roleLabel(kind, departmentName?)`, `runtimeLabel(runtime)` and
`relativeTime(unixMilliseconds, compact?, now?)`. Compact times omit “ago”.
`initial(name)` uses one grapheme. `departmentHue(id)` stays stable on rename.

`issueNumber(issue)` is a display label. It keeps short Latin names of up
to three letters and otherwise takes the first two letters or digits.
Backend produces BA-14 and Web produces WEB-6. Use the actual UUIDs in
[links](browser.md) regardless of the displayed prefix.

## Layout and controls

Use `.pane`, `.bar`, `.scroll`, `.col`, `.row`, `.grow`, `.mut`, `.sm`,
`.num`, `.cut`, `.stack`, `section.group`, `.only-wide` and `.only-small`
as in the [layout](../design/layout.html). A `.list` holds `.li` issue
rows in glyph, number (`.k`), title, worker (`.d`) and time order. Use
`.sect` for form sections and wrap each Charlotte Input or labeled Select
in a `.field`.

Use Charlotte Button's default, `outline` or `ghost` variant and default,
`sm`, `icon` or `icon-sm` size. Use `asChild` on Button for a link or on
DialogTrigger and DropdownMenuTrigger around a Button. Label icon-only
controls in both languages. Add `className="product"` to portaled
SelectContent, DropdownMenuContent and DialogContent. Set
`showCloseButton={false}` on DialogContent and supply a localized
DialogClose action because the built-in close label is English only.
