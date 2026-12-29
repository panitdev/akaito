//! Observe the same element that participates in layout and paints. A probe
//! has no layout box, event target, or style of its own.
use gpui::{prelude::*, *};
pub trait Probe: Styled + IntoElement {
    fn probe(self, name: &'static str) -> AnyElement {
        self.measure(name, None, None)
    }
    fn words(self, name: &'static str, value: impl Into<SharedString>) -> AnyElement
    where
        Self: ParentElement,
    {
        let value = value.into();
        let text = StyledText::new(value.clone());
        let layout = text.layout().clone();
        self.child(text).measure(name, Some(value), Some(layout))
    }
    fn measure(
        mut self,
        name: &'static str,
        value: Option<SharedString>,
        layout: Option<TextLayout>,
    ) -> AnyElement {
        #[cfg(feature = "specimen")]
        {
            let mut style = Style::default();
            style.refine(self.style());
            capture::Measured {
                child: self.into_any_element(),
                name,
                style: Box::new(style),
                value,
                layout,
                range: None,
            }
            .into_any_element()
        }
        #[cfg(not(feature = "specimen"))]
        {
            let _ = (&mut self, name, value, layout);
            self.into_any_element()
        }
    }
}
impl<T: Styled + IntoElement> Probe for T {}

// Inline mentions are painted as runs in a single selectable paragraph.
// Observe the same shaped runs, without adding a child to the layout.
pub(super) fn inline_mentions(
    name: &'static str,
    text: StyledText,
    value: &SharedString,
    highlights: Vec<(std::ops::Range<usize>, HighlightStyle)>,
) -> AnyElement {
    #[cfg(feature = "specimen")]
    {
        let layout = text.layout().clone();
        let mut child = text.into_any_element();
        for (range, style) in highlights.into_iter().rev() {
            let Some(weight) = style.font_weight else {
                continue;
            };
            let mut resolved = Style::default();
            let mut run = StyleRefinement::default().font_weight(weight);
            if let Some(color) = style.color {
                run = run.text_color(color);
            }
            resolved.refine(&run);
            child = capture::Measured {
                child,
                name,
                style: Box::new(resolved),
                value: Some(SharedString::from(value[range.clone()].to_owned())),
                layout: Some(layout.clone()),
                range: Some(range),
            }
            .into_any_element();
        }
        child
    }
    #[cfg(not(feature = "specimen"))]
    {
        let _ = (name, value, highlights);
        text.into_any_element()
    }
}

#[cfg(feature = "specimen")]
pub mod capture {
    use super::*;
    use serde_json::{Value, json};
    use std::{cell::RefCell, collections::HashMap};
    #[derive(Default)]
    struct Frame {
        nodes: Vec<(&'static str, Value)>,
    }
    thread_local! {static FRAME:RefCell<Option<Frame>>=const{RefCell::new(None)};}
    thread_local! {static RECORDING:RefCell<Option<std::fs::File>>=const{RefCell::new(None)};}
    pub(crate) fn start_frames() {
        let out = std::path::PathBuf::from(std::env::var_os("AKAITO_XVFB_FRAMES").unwrap());
        let file = std::fs::File::create(out.join("frames.jsonl")).unwrap();
        RECORDING.set(Some(file));
        start();
    }
    pub fn start() {
        FRAME.set(Some(Frame::default()))
    }
    pub fn snapshot() -> Vec<Value> {
        FRAME.with_borrow(|f| {
            let mut seen = HashMap::<_, usize>::new();
            f.as_ref()
                .unwrap()
                .nodes
                .iter()
                .map(|(name, node)| {
                    let index = seen.entry(name).or_default();
                    let mut node = node.clone();
                    node["key"] = json!(format!("{name}[{index}]"));
                    *index += 1;
                    node
                })
                .collect()
        })
    }

    pub struct Measured {
        pub child: AnyElement,
        pub name: &'static str,
        pub style: Box<Style>,
        pub value: Option<SharedString>,
        pub layout: Option<TextLayout>,
        pub range: Option<std::ops::Range<usize>>,
    }
    fn channels(color: Hsla) -> [u8; 4] {
        let c = color.to_rgb();
        [c.r, c.g, c.b, c.a].map(|x| (255. * x).round() as u8)
    }
    // BoundsObserver callbacks run during the actual paint of Charlotte
    // parts which have no public child slot. The caller supplies only the
    // presentation it passed to Charlotte and the observed window bounds.
    pub(crate) fn observed(
        name: &'static str,
        b: Bounds<Pixels>,
        style: StyleRefinement,
        value: Option<String>,
    ) {
        FRAME.with_borrow_mut(|frame| {
            let Some(f) = frame else {
                return;
            };
            if b.size.width <= px(1.) || b.size.height <= px(1.) {
                return;
            }
            let mut node = json!({
                "x": f32::from(b.left()), "y": f32::from(b.top()),
                "w": f32::from(b.size.width), "h": f32::from(b.size.height)
            });
            let mut s = Style::default();
            s.refine(&style);
            let rem = px(16.);
            let mut text = TextStyle::default();
            text.refine(&s.text);
            presentation(&mut node, &s, b, rem);
            if name == "icon" || value.is_some() {
                node["color"] = json!(channels(text.color));
            }
            if let Some(value) = value {
                let decimal = |x: f32| Value::Number(x.to_string().parse().unwrap());
                node["size"] = decimal(text.font_size.to_pixels(rem).into());
                node["weight"] = json!(text.font_weight.0);
                node["line"] = decimal(text.line_height.to_pixels(text.font_size, rem).into());
                node["mono"] = json!(text.font_family.contains("Mono"));
                let pad = s
                    .padding
                    .to_pixels(size(b.size.width.into(), b.size.height.into()), rem);
                let lines = if text.white_space == WhiteSpace::Nowrap {
                    1
                } else {
                    ((b.size.height - pad.top - pad.bottom)
                        / text.line_height.to_pixels(text.font_size, rem))
                    .round() as usize
                };
                node["lines"] = json!(lines.max(1));
                node["text"] = json!(value.split_whitespace().collect::<Vec<_>>().join(" "));
            }
            f.nodes.push((name, node));
        });
    }
    fn presentation(node: &mut Value, s: &Style, b: Bounds<Pixels>, rem: Pixels) {
        if let Some(bg) = s
            .background
            .as_ref()
            .and_then(Fill::color)
            .and_then(|bg| bg.as_solid())
            .filter(|bg| bg.a > 0.)
        {
            node["background"] = json!(channels(bg));
        }
        let border = f32::from(s.border_widths.top.to_pixels(rem));
        if border > 0.
            && let Some(color) = s.border_color
        {
            let [r, g, b, a] = channels(color);
            node["border"] = json!([border, r, g, b, a]);
        }
        let r = s.corner_radii.to_pixels(rem);
        if r.top_left > px(0.) {
            let cap = b.size.width.min(b.size.height) / 2.;
            node["radius"] = json!(
                [r.top_left, r.top_right, r.bottom_right, r.bottom_left]
                    .map(|x| f32::from(x.min(cap)))
            );
        }
    }
    impl Measured {
        fn record(&self, b: Bounds<Pixels>, w: &Window, f: &mut Frame) {
            let b = if let (Some(range), Some(layout)) = (&self.range, &self.layout) {
                let Some(run) = self.value.as_ref() else {
                    return;
                };
                let Some(end) = layout.position_for_index(range.end) else {
                    return;
                };
                // Include each shaped caret, so a wrapped or bidirectional run
                // reports its own horizontal extent, not the paragraph width.
                let mut left = end.x;
                let mut right = end.x;
                let mut top = end.y;
                let mut bottom = end.y;
                for (offset, _) in run.char_indices() {
                    if let Some(p) = layout.position_for_index(range.start + offset) {
                        left = left.min(p.x);
                        right = right.max(p.x);
                        top = top.min(p.y);
                        bottom = bottom.max(p.y);
                    }
                }
                // An inline span occupies the font's ascent and descent
                // inside its line box, including on wrapped lines.
                let mut style = w.text_style();
                style.refine(&self.style.text);
                let font = w.text_system().resolve_font(&style.font());
                let size = style.font_size.to_pixels(w.rem_size());
                let height = w.text_system().ascent(font, size).round()
                    + w.text_system().descent(font, size).abs().round();
                let leading = (layout.line_height() - height) / 2.;
                Bounds::from_corners(
                    point(left, top + leading),
                    point(right, bottom + leading + height),
                )
            } else {
                b
            };
            let shown = b.intersect(&w.content_mask().bounds);
            if shown.size.width <= px(1.) || shown.size.height <= px(1.) {
                return;
            }
            let rem = w.rem_size();
            let s = &self.style;
            let mut node = json!({"x":f32::from(b.origin.x),"y":f32::from(b.origin.y),"w":f32::from(b.size.width),"h":f32::from(b.size.height)});
            presentation(&mut node, s, b, rem);
            let mut text = w.text_style();
            text.refine(&s.text);
            if self.name == "icon" || self.value.is_some() {
                node["color"] = json!(channels(text.color));
            }
            if let Some(value) = &self.value {
                // Like getComputedStyle, report the resolved style before pixel snapping.
                let line = f32::from(text.line_height.to_pixels(text.font_size, rem));
                let decimal = |x: f32| Value::Number(x.to_string().parse().unwrap());
                let lines = if let Some(layout) = &self.layout
                    && self.range.is_none()
                {
                    layout.wrapped_text().lines().count()
                } else {
                    let padding = s
                        .padding
                        .to_pixels(size(b.size.width.into(), b.size.height.into()), rem);
                    ((f32::from(b.size.height - padding.top - padding.bottom) / line).round()
                        as usize)
                        .max(1)
                };
                node["text"] = json!(value.split_whitespace().collect::<Vec<_>>().join(" "));
                node["lines"] = json!(lines);
                node["size"] = decimal(f32::from(text.font_size.to_pixels(rem)));
                node["weight"] = json!(text.font_weight.0);
                node["line"] = decimal(line);
                node["mono"] = json!(text.font_family.contains("Mono"));
            }
            f.nodes.push((self.name, node));
        }
    }
    impl Element for Measured {
        type RequestLayoutState = ();
        type PrepaintState = ();
        fn id(&self) -> Option<ElementId> {
            None
        }
        fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
            None
        }
        fn request_layout(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            w: &mut Window,
            cx: &mut App,
        ) -> (LayoutId, ()) {
            (self.child.request_layout(w, cx), ())
        }
        fn prepaint(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            _: Bounds<Pixels>,
            _: &mut (),
            w: &mut Window,
            cx: &mut App,
        ) {
            self.child.prepaint(w, cx);
        }
        fn paint(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            b: Bounds<Pixels>,
            _: &mut (),
            _: &mut (),
            w: &mut Window,
            cx: &mut App,
        ) {
            FRAME.with_borrow_mut(|frame| {
                if let Some(f) = frame {
                    if self.name == "v-frame" {
                        *f = Frame::default()
                    }
                    self.record(b, w, f)
                }
            });
            self.child.paint(w, cx);
            // The popup paints over the log last. In reading order its
            // options precede the recipient and the text they complete.
            if self.name == "v-mentions" {
                FRAME.with_borrow_mut(|frame| {
                    let Some(frame) = frame else { return };
                    let nodes = &mut frame.nodes;
                    if let Some(start) = nodes.iter().rposition(|(name, _)| *name == "v-mentions")
                        && let Some(form) = nodes[..start]
                            .iter()
                            .rposition(|(name, _)| *name == "v-box")
                    {
                        nodes[form..].rotate_left(start - form);
                    }
                });
            }
        }
    }

    // The overlay host paints after the page. Flush only after both have
    // painted, so the motion trace includes the actual menu and dialog rows.
    pub(crate) fn end_frame() -> impl IntoElement {
        canvas(
            |_, _, _| (),
            |_, _, _, _| {
                RECORDING.with_borrow_mut(|file| {
                    use std::io::Write;
                    if let Some(file) = file {
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_millis();
                        writeln!(file, "{}", json!([now, snapshot()])).unwrap();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}
