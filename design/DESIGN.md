# Web design

For how the web looks and moves, the "Web" section and `web.html` replace `layout.html` (2026-12-28). `layout.html` still shows which screens, states and wording exist.

`layout.html` was the first layout. Open it in a browser: every screen has a hash (`#home`, `#issue`, `#issues`, `#inbox`, `#machines`, `#settings`, `#welcome`), and it follows the system's light or dark theme. The data is made up.

If a screen is missing, extend what is there. If the layout and `SPEC.md` disagree, `SPEC.md` wins; note it in `PROGRESS.md`.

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
- **The logo** is the script wordmark in `design/brand`. Its red thread is the one exception to the rule above and appears only in the README, the app icon, the favicon and the sign-in screen (owner update, 2026-12-28). Everywhere else inside the apps, use the single-color wordmark.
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

## Sign-in logo

Approved by the owner on 2026-12-28 for web, Android and desktop. The wordmark
is written once in 3 s when the sign-in screen opens: one slow start, one
peak, one long glide, with the red crossbar pulled across last. It is 240 px
wide and is the one motion of that length in the apps.

- `web/src/brand/wordmark.json` holds the strokes and, for each frame,
  how far the ink has come. All three apps read it, so change the motion there.
- `seconds` in that file is how long the whole takes in all three apps. The
  curve keeps its shape at any length.
- The form is usable from the first frame and never moves.
- It does not start over on typing, an error, the next sign-in step or a turned
  phone. A new sign-in screen, as after signing out, writes it again.
- Ink that is on the page stays where it is, the red thread included.
- A frame counts for at most 100 ms, so after a pause the pen goes on from where
  it was. A slow device still keeps to `seconds`.
- Reduced motion shows the finished logo at once.

## Android

Approved by the owner on 2026-12-27. On Android this section replaces the
drawer, the phone layout in the table above and the values in "Native motion".
The rules for red, amber, actor shapes, status labels, wording and reduced
motion still apply. This section does not change the web or desktop apps.

Charlotte sets how it looks: color meaning, type hierarchy, corner softness,
density and status glyphs. Android sets how it feels: bottom navigation,
sheets, predictive back, springs, press response, light haptics, insets, 48 dp
targets and the system font size. This is not a port of Charlotte.

- **One small set of parts** in the `dev.akaito.ui` package: icon, button, icon
  button, list row, property chip, sheet, text field, top bar, bottom bar and
  notice. Add a part or an option only when a screen uses it. Screens use these
  parts, not Material components. A part may wrap Material where gestures or
  accessibility are easy to get wrong, as in sheets.
- **Few values.** Five text styles, six spacing steps and three corner radii.
  Define every color role that is used, in light and dark. No literal sizes,
  colors or animation specs in screens.
- **Vector icons** of one stroke width and optical size. Never font glyphs.
- **Navigation.** A floating bottom bar holds chat, issues and "Needs you",
  with its count. It expands to departments, workspace and account.
- **Lists.** Issues are borderless rows: status icon, title, then at most one
  quiet line. Always show the worker and whether approval is needed.
- **Issue.** Large title, then chips for status, worker and repository, then
  the body and activity joined by a thin line. The composer stays at the bottom.
- **Choices** open in a sheet with a check at the current value.
- **Motion** uses one shared set of springs for press, navigation, sheets and
  reordering. It keeps velocity, can be reversed midway and never delays input.
  Screens travel the full width and follow the back gesture. Rows move to their
  new place when a status changes. Reduced motion removes the travel.

- **Control feedback** (owner update, 2026-12-28). Keep touch and accessibility
  targets at least 48 dp in both directions. Clip all feedback to the visible
  surface and its corners. Hover adds a quiet, even tint until exit or touch.
  Only keyboard focus draws an outline. Use a bounded Compose ripple in the
  content color for solid, tonal and outlined controls in both themes.
  With reduced motion, feedback is immediate and scale stays at rest.

### Android motion acceptance

Set on 2026-12-27 at the owner's request, so that easy effects are not passed
off as finished motion. A row passes only when it does what "Required" says and
has the evidence below. A fade, a tint or a snap in place of required movement
is a fail, even if it looks acceptable.

| Interaction | Required | Fails if |
|---|---|---|
| Open and close an issue | Page follows one spring; the row's title travels into the issue title and back to the row it came from | Title pops or duplicates; opening waits for data; content moves after arrival |
| Back gesture | Page position equals finger travel; release continues at the finger's velocity; cancel returns the same way | Eased or delayed tracking; a visible restart on release |
| Press | Ripple starts at the touch point and remains visible on a short tap. Buttons may spring back from a slight scale. Rows and cards ripple in place | Extra press tint, feedback outside the visible shape, or a missed tap |
| Sheet | Tracks the finger 1:1, keeps velocity both when settling and when dismissing, can be caught midway | Release velocity lost; cannot be caught |
| Bottom bar | One selection shape slides between tabs; the menu grows out of the bar and returns into it | Two backgrounds crossfade; menu appears as a separate panel |
| Row after a status change | On return, the row is seen moving from its old group to the new one, once | It moved while hidden, or replays on refresh |
| New message | Arrives and pushes the tail up in one movement; someone reading history does not move | List jumps; two separate movements |
| Streaming text | Only new text fades, once; finished text never dims | Opacity restarts on each update |
| Run and approval cards | Size, color and content change together as one movement | Controls vanish before the card settles |
| Counts, status and icons | Digits roll in the direction of change; glyphs morph or swap in place | Instant change |
| Loading | Content replaces the placeholder without moving anything; no loader under 150 ms | Layout shift; flash of a loader |
| Keyboard | Composer, list and bottom bar move with the keyboard's own animation, frame by frame | Bar or list moves separately |

**Numbers, at 60 Hz:**

- Press shows within 2 frames of touch down. Navigation shows movement within
  100 ms of the tap.
- 95% of the travel completes within 120 ms for button scale, 300 ms for pages and
  350 ms for sheets. Overshoot is at most 2%.
- When interrupted, the next frame continues from the shown position, and the
  starting velocity is within 10% of the previous one. No reset to 0 or 1.
- Nothing moves more than 1 dp in a frame unless an animation or finger moves it.
- Opening and closing an issue six times on the S10, release-like build, median
  of three runs: at most 12% janky frames and p95 at most 73 ms. That is what
  Linear 1.113.0 measured the same way on this phone (12.07%, 73 ms). Aim for
  5%. Scrolling 500 rows: at most 5% janky.
- Fixed durations are allowed only for opacity up to 100 ms and the running
  pulse. With reduced motion, state changes at once and nothing travels.

**Evidence for every row:** a test that steps the clock and asserts positions or
values on intermediate frames, not only the end state; and consecutive frames
from the phone, looked at by someone who did not write the code. Record each row
in `PROGRESS.md` as pass, fail or not verified, with the measured value. Still
screenshots of end states and reading the code are not evidence. Changing a
number or a row here needs the owner's approval.

## Web

The conversation UI, set on 2026-12-30. It replaces the draft in `web.html`,
which stays only as history. `web/preview.html` under `bun run dev` shows every
screen with sample data. The desktop app does not change. The rules for red,
amber, actor shapes, status labels, wording, widths, 44 px targets, keyboard use
and reduced motion still apply.

- **A messenger.** A narrow rail switches between Rooms and Issues. Each room is
  a department, with its working and waiting issues hanging under it on a
  thread. The thread is red only to an issue that is running. Machines, API keys
  and sign-out are in the account menu.
- **Few values.** The text styles, spacing steps, corners and motion are named
  once, in `styles.css` and `motion.tsx`. Corners are 12, 16 and 22 px. Controls
  keep Charlotte's own size and pill shape; do not override them.
- **Everyone has a bubble.** Yours is on the right without a name. Others have
  their mark, name and time above. Say who a message is for only when that is
  another agent.
- **People keep a color.** It comes from their id and is the same everywhere.
  Shape still tells the role: rounded square, outlined circle, solid circle.
- **Boxes mean something.** A bubble, a card of issues opened by a message, a
  comment, a request that needs you. Lists have no boxes and no lines.
- **One quiet line.** At most one line of secondary text per item. Show delivery
  only while it is missing or has a problem. Tool steps, tokens and the model
  are not in a conversation; "Run details" in the work log opens them.
- **Agents talking to each other** are one line that opens to each message with
  its issue number. Workers do not read the room, so it must not look shared.
- **Reply where you are asked.** Buttons sit under the message that asks. An
  issue's own actions are in one place: the top of the quick view, or beside the
  content on the full page. The work log does not repeat them.
- **The composer names its recipient**, and a line under it says who gets the
  message. The draft stays until it is saved.
- **An issue has two sizes.** Beside its room it shows the work log. The full
  page has the title, description, properties and one timeline of comments and
  changes, with the work log on a second tab. Text is edited where it stands and
  saves when you leave it. Below 1181 px the properties fold under the title.
- **The Issues page** starts with what needs you, as cards you can answer, then
  lists every issue by state or room.
- **Standing conditions**, such as a machine that is off or a promised wake-up,
  are lines above the composer. They go when they are over.
- **Phone width.** Rooms and Issues are a bar at the bottom. A room or an issue
  takes the whole screen with a back arrow. The side panel covers the room.
- **Settings** are three parts: department, coordinator, worker. The coordinator's
  place is a choice between the machine's name and the server, each with one line
  on what it can and cannot do. Provider and model appear under it only for the
  server. Without a key, the key field takes the model's place.
- **API keys** belong to the workspace and are managed in one dialog, opened from
  the settings. A saved key is never shown, not even in part.

### Web motion acceptance

A fade or a snap in place of required movement is a fail. `framer-motion` with
one shared set of springs in one file; CSS only for hover and press.

| Interaction | Required | Fails if |
|---|---|---|
| Open and close an issue, over 820 px | The pane slides from the right as the chat narrows, in one movement; closing reverses it. Works again from the shown position when reversed midway | Chat jumps or its text wraps on every frame; opening waits for data |
| Open and close, up to 820 px | The issue travels the full width over the chat and back | Cut, or a blank page in between |
| Switch between issues | Header and composer stay; only the content changes | The pane slides again or blinks |
| Change page | New content appears within 160 ms with at most 8 px of travel; the selection slides to the new tab or room | Whole screen blinks |
| Status change | The row moves to its new group once, and its glyph changes in place | Row disappears and reappears |
| New row or message | Neighbors make room in one movement; someone reading history does not move | List jumps |
| Expand and collapse an exchange or the properties | Height and chevron move together, reversible | Snap; content overflows |
| Decide an approval | Card settles from request to result in one movement | Buttons vanish before the card settles |
| Press and hover | Buttons scale slightly, rows tint, within 100 ms | Rows scale, or feedback leaves the shape |
| Loading | No loader under 150 ms; content replaces it without moving anything | Flash of a loader; layout shift |

Animate transforms and opacity. Animate height only for expand, collapse and
approval cards. Travel ends within 350 ms with at most 2% overshoot, and never
delays input or focus. With reduced motion, state changes at once.

**Evidence:** for each row a browser test that reads positions on intermediate
frames, not only the end state, plus consecutive frames that were looked at.
Record each row in `PROGRESS.md` as pass, fail or not verified.

## Desktop

Set on 2026-12-27. The GPUI app uses `charlotte-gpui` for its theme, controls,
menus, dialogs, sidebar, chat, run steps and streaming text, including `labs`.
It keeps the layout in `layout.html` and the rules above. Akaito's own parts are
the ones listed under "Components". Do not rebuild a part that Charlotte has. If
one falls short, record the gap for that repository instead of copying it here.

Where Charlotte defines a motion, use it. The values in "Native motion" cover
only Akaito's own parts. A row below passes only with the evidence under
"Android motion acceptance": a test that steps time through intermediate frames,
and consecutive frames judged by someone who did not write the code. A fade or a
snap in place of required movement is a fail.

| Interaction | Required | Fails if |
|---|---|---|
| Work in progress | Shown inside the control or message it belongs to | A row appears and pushes the window |
| Open and close an issue | Panes resize continuously; the card's title travels from the card itself, by mouse or keyboard | Widths snap, the whole body fades, or the title starts at the pointer |
| New message | The sent text leaves the composer and the log moves up once; reading history stays still | List jumps |
| Streaming | Text appears steadily between network updates, each part fading once | Lumps of text, or finished text dims |
| Expand and collapse | Follows the measured content height | A fixed height is assumed; a jump at the end |
| Approval card | Arrives, is decided and settles as one movement | Neighbors jump |
| Menus and dialogs | Open from their control and close back; focus returns | Appear or vanish at once |
| Hover, press, selection | Selection stays visible while hovered or pressed | Hover removes the selected background |
| Interruption | Reversing continues from the shown position | Restart from an end value |
| Reduced motion | State changes at once | Anything travels |

**Numbers**, in the owner's window, active, at the monitor's own rate, release
build: at most 5% of frames later than 1.5 refresh intervals during each row
above, and none over 50 ms. No frames are requested once everything is still.
The lower rate for an inactive window stays.
