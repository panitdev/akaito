# Web reference

The desktop app must match the web app. These files say what that means. They
are measured from `web/preview.html`, never written by hand.

- `fixture.{en,ko}.json`: the props of every screen, from `web/src/product/view/sample.ts` at a fixed time.
- `web.json`: every element of every scene with its place, text and style.
- `motion.json`: the web's shared spring, one value per millisecond.
- `shots/`: the same scenes as pictures. Not in Git.
- `compare.py`: compares the desktop's dump and pictures with these.

Measure again after a web change: `node desktop/reference/capture.mjs <web dir with node_modules>`.

A scene is `<screen>[+<state>]`. A file name is `<scene>-<width>-<en|ko>-<light|dark>`.

## The desktop's side

`akaito-desktop --reference <out dir> [scene filter]`, built with the `specimen`
feature, draws the scenes from the fixtures in windows of the same size and
writes `desktop.json` in the format of `web.json`, plus one PNG per scene. An
element is reported under the web's name for it: its first `v-` class, or the
tag for a heading, button, link or field without one, and its place among the
elements with that name in reading order (`v-bubble[2]`).
