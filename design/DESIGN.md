# Web design

`layout.html` is the layout to build. Open it in a browser: every screen has a hash (`#home`, `#issue`, `#issues`, `#inbox`, `#machines`, `#settings`, `#welcome`), and it follows the system's light or dark theme. The data is made up.

Reproduce its structure, spacing, wording and responsive behavior. Do not redesign it. If a screen is missing, extend what is there. If the layout and `SPEC.md` disagree, `SPEC.md` wins; note it in `PROGRESS.md`.

## Idea

You keep one conversation with a department while its issues run beside it. Opening an issue never closes the chat on a wide screen.

| Width | Department | Issue open |
|---|---|---|
| Over 1180 px | Chat, with issues at the right | Chat, with the issue at the right |
| 821–1180 px | The same, narrower | Issue replaces the chat |
| Up to 820 px | Chat; an "Issues" button switches to the list | Issue fills the screen; the sidebar is a drawer |

The open issue is part of the URL, so links and the Back button work. Keep the chat's scroll position and draft when an issue opens or closes.

## Rules

- **Red means a live thread.** Use `--thread` only for work running now and for the issue that is open. Not for buttons, errors or decoration. Errors use Charlotte's `destructive` with an icon and words.
- **Amber means it needs the user:** approvals and reviews. Nothing else.
- **Shape tells who acted.** Rounded square: coordinator. Outlined circle: worker. Solid circle: person. Hue tells the department. Always write the name, and the role where someone first appears in a thread.
- Every status has its own glyph and a text label. Never rely on color alone.
- Group with space and headings. Borders are for things you can open or for lists.
- One solid button per view, at most. Name the action: "Allow once", "Mark done".
- Say what happens, briefly. For example, the issue composer says whether the worker sees a comment right away or after its current step.
- Do not add stat tiles, charts, gradients, emoji, all-caps labels, helper text that repeats a heading, or explanations of how the product works.

## Components

`data-c` in the HTML names the Charlotte component. Use it rather than copying the HTML's CSS.

- `Sidebar`, `AgentChatLog`, `AgentChatTurn`, `AgentUserMessage`, `AgentReply`, `AgentNotice`, `AgentApproval`, `AgentChatComposer` and `AgentRun` come from `@charlotte-ui/labs`. Follow their doc comments for streaming, follow-scroll and send motion.
- `AgentRun` defaults to 64 px nodes. Use about 26 px here.
- Buttons, inputs, selects, menus and dialogs are Charlotte's. The issue composer also needs a mention menu.
- Akaito's own: `ActorMark`, `StatusGlyph`, `IssueCard`, `ApprovalCard` if Charlotte's cannot match the layout, and the page shells.
- Put the color tokens from `layout.html` in the app's CSS, over `@charlotte-ui/theme`. Charlotte's dark variant uses a `.dark` class, so set it from the system setting.
- Charlotte's peer range is `framer-motion` 12. Do not install a newer major version.
- Fonts: Pretendard Variable and Geist Mono, served by the app.

## Also design these states

Empty chat, issue with no worker, queued, stopping, stopped, failed, unknown after a crash, machine offline, revoked machine, expired approval, a resumed session that lost its history, and loading. Use the same parts: a glyph, one sentence and the next action.

## Check

After M3, the owner reviews the UI by hand. Agents do only the short check in `PROMPT.md` and do not repeat the full comparison below.

For M3 (passed on 2026-12-26): look at screenshots of every screen at 1440, 1000 and 390 px, in light and dark, in English and Korean, next to `layout.html`. Fix differences before passing M3. Nothing scrolls sideways, everything works by keyboard, touch targets are at least 44 px on small screens, and motion stops under reduced motion.

## Native motion

Use logical pixels (dp on Android). Ease out with cubic (0.2, 0, 0, 1).
Start actions immediately and retarget from the displayed value on reversal.

- **Feedback, 90 ms.** Fade press, hover and focus surfaces. Keep the focus
  outline visible. Reveal streamed suffixes together, without a typing queue.
- **Change, 160 ms.** Fade loading into content. Lift new messages and
  activity 6 px into place. Crossfade glyph and label on status changes.
  Pulse only the live running glyph on a gentle 1.2 s round trip.
  Expand details from their heading. Fade menus and dialogs at their anchor.
- **Navigation, 240 ms.** Carry a selected card's title and mark into the
  issue header from the card position. Reverse on return. Slide chat and
  list by 16 px in navigation order. Move drawers, sidebars and sheets from
  their edge. Keep wide chat mounted. Bring approval cards in like activity,
  then collapse controls into the attributed decision over 160 ms.

Track seen IDs per workspace. Initial history, polling, scrolling back and
reopening never replay arrivals. Follow only at the tail. Preserve scroll
anchors and drafts by conversation. System reduced motion sets durations
to zero and leaves a static running glyph. Keep red and amber rules intact.
