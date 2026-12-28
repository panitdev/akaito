//! The logo, written once by a pen when the sign-in screen opens. The web app's
//! wordmark.json holds, for every stroke, the line the pen follows and how far
//! the ink has come on each frame. All three apps paint the same file.
use gpui::*;
use serde::Deserialize;
use std::{
    sync::LazyLock,
    time::{Duration, Instant},
};

type Point2 = [f32; 2];

#[derive(Deserialize)]
struct Source {
    start: usize,
    path: [Vec<i32>; 4],
    ends: [Vec<i32>; 4],
    #[serde(default)]
    fills: Vec<Fill>,
}
#[derive(Deserialize)]
struct Fill {
    start: usize,
    points: Vec<Point2>,
}
#[derive(Deserialize)]
struct Dot {
    start: usize,
    center: Point2,
    scale: Vec<f32>,
    path: String,
}
#[derive(Deserialize)]
struct Art {
    ink: String,
    thread: String,
}
#[derive(Deserialize)]
struct Data {
    /// How long the whole takes.
    seconds: f32,
    frames: usize,
    #[serde(rename = "box")]
    view: [f32; 4],
    strokes: Vec<Source>,
    thread: Source,
    dot: Dot,
    art: Art,
}

struct Line {
    points: Vec<Point2>,
    /// How far the ink reaches to the right and left of the line.
    reach: Vec<Point2>,
    /// Distance from the start of the line.
    at: Vec<f32>,
    /// Unit vector to the right of the line.
    normals: Vec<Point2>,
}
impl Line {
    fn new(points: Vec<Point2>, reach: Vec<Point2>) -> Self {
        let mut distance = 0.;
        let last = points.len() - 1;
        let at = (0..=last)
            .map(|i| {
                let [a, b] = [points[i.saturating_sub(1)], points[i]];
                distance += (b[0] - a[0]).hypot(b[1] - a[1]);
                distance
            })
            .collect();
        let normals = (0..=last)
            .map(|i| {
                let [a, b] = [points[i.saturating_sub(2)], points[(i + 2).min(last)]];
                let (x, y) = (b[0] - a[0], b[1] - a[1]);
                let length = x.hypot(y).max(1e-6);
                [-y / length, x / length]
            })
            .collect();
        Self {
            points,
            reach,
            at,
            normals,
        }
    }
    fn length(&self) -> f32 {
        self.at[self.at.len() - 1]
    }
}

struct Stroke {
    start: usize,
    line: Line,
    ends: [Vec<f32>; 4],
    fills: Vec<Fill>,
}
impl From<Source> for Stroke {
    fn from(source: Source) -> Self {
        // Lengths are stored as differences, in twentieths.
        let lengths = |steps: Vec<i32>| -> Vec<f32> {
            let mut value = 0;
            steps
                .into_iter()
                .map(|step| {
                    value += step;
                    value as f32 / 20.
                })
                .collect()
        };
        let pairs = |a: Vec<f32>, b: Vec<f32>| a.into_iter().zip(b).map(|(a, b)| [a, b]).collect();
        let [x, y, right, left] = source.path.map(lengths);
        Self {
            start: source.start,
            line: Line::new(pairs(x, y), pairs(right, left)),
            ends: source.ends.map(lengths),
            fills: source.fills,
        }
    }
}

struct Logo {
    seconds: f32,
    frames: usize,
    view: [f32; 4],
    strokes: Vec<Stroke>,
    thread: Stroke,
    dot: Dot,
    dot_shape: Vec<Vec<Point2>>,
    art: [Vec<Vec<Point2>>; 2],
}

static LOGO: LazyLock<Logo> = LazyLock::new(|| {
    let data: Data =
        serde_json::from_str(include_str!("../../web/src/brand/wordmark.json")).unwrap();
    Logo {
        seconds: data.seconds,
        frames: data.frames,
        view: data.view,
        strokes: data.strokes.into_iter().map(Stroke::from).collect(),
        thread: data.thread.into(),
        dot_shape: contours(&data.dot.path),
        dot: data.dot,
        art: [contours(&data.art.ink), contours(&data.art.thread)],
    }
});

/// Reads an SVG path made only of absolute straight lines, as the logo's are.
fn contours(path: &str) -> Vec<Vec<Point2>> {
    path.split('M')
        .skip(1)
        .map(|contour| {
            contour
                .trim_end_matches('Z')
                .split('L')
                .map(|point| {
                    let (x, y) = point.split_once(' ').unwrap();
                    [x.parse().unwrap(), y.parse().unwrap()]
                })
                .collect()
        })
        .collect()
}

fn mix(a: f32, b: f32, u: f32) -> f32 {
    a + (b - a) * u
}

/// A table's value at a frame that may lie between two entries.
fn sample(table: &[f32], frame: f32) -> f32 {
    let last = table.len() - 1;
    let i = (frame.max(0.) as usize).min(last);
    let u = (frame - i as f32).clamp(0., 1.);
    mix(table[i], table[(i + 1).min(last)], u)
}

/// Half the width of a round nib, at a distance from its end.
fn nib(distance: f32, length: f32) -> f32 {
    if distance >= length {
        1.
    } else if distance <= 0. {
        0.
    } else {
        let u = distance / length;
        (u * (2. - u)).sqrt()
    }
}

/// Outlines the ink from `tail` to `tip`, whose nibs have the given lengths.
fn ink(line: &Line, [tail, tip, tail_nib, tip_nib]: [f32; 4]) -> Option<Vec<Point2>> {
    let from = tail.max(0.);
    let to = tip.min(line.length());
    if to - from < 0.05 {
        return None;
    }
    // The nibs curve faster than the line's own points can follow.
    let end = ((to - from) / 2.).min(4.);
    let near = |k: u8| end * (f32::from(k) / 8.).powi(2);
    let inner = from + if tail > 0. { end } else { 0. };
    let stops = (0..=if tail > 0. { 8 } else { 0 })
        .map(|k| from + near(k))
        .chain(
            line.at
                .iter()
                .copied()
                .filter(|d| *d > inner && *d < to - end),
        )
        .chain((0..=8).rev().map(|k| to - near(k)));

    let mut i = 0;
    let mut edges = [Vec::<Point2>::new(), Vec::new()];
    for stop in stops {
        while i < line.at.len() - 2 && line.at[i + 1] < stop {
            i += 1;
        }
        let u = ((stop - line.at[i]) / (line.at[i + 1] - line.at[i])).clamp(0., 1.);
        let between = |table: &[Point2]| {
            [
                mix(table[i][0], table[i + 1][0], u),
                mix(table[i][1], table[i + 1][1], u),
            ]
        };
        let width = nib(tip - stop, tip_nib) * nib(stop - tail, tail_nib);
        let [x, y] = between(&line.points);
        let [nx, ny] = between(&line.normals);
        let [right, left] = between(&line.reach);
        for (edge, reach) in edges.iter_mut().zip([right, -left]) {
            let point = [x + nx * reach * width, y + ny * reach * width];
            // Inside a tight bend the edge would fold back. Hold it there until
            // the pen has moved past.
            let held = edge
                .last()
                .copied()
                .filter(|last| (point[0] - last[0]) * ny < (point[1] - last[1]) * nx);
            edge.push(held.unwrap_or(point));
        }
    }
    let [mut outline, back] = edges;
    outline.extend(back.into_iter().rev());
    Some(outline)
}

struct Shape {
    thread: bool,
    even_odd: bool,
    contours: Vec<Vec<Point2>>,
}

impl Logo {
    /// Everything to paint, back to front. Without a frame, the drawn logo: the
    /// last frame lies on it to within a fraction of a pixel.
    fn shapes(&self, frame: Option<f32>) -> Vec<Shape> {
        let shape = |thread, even_odd, contours| Shape {
            thread,
            even_odd,
            contours,
        };
        let Some(frame) = frame else {
            let [ink, thread] = &self.art;
            return vec![
                shape(false, true, ink.clone()),
                shape(true, true, thread.clone()),
            ];
        };
        let ends = |stroke: &Stroke, since| std::array::from_fn(|i| sample(&stroke.ends[i], since));
        let mut shapes = vec![];
        for stroke in &self.strokes {
            let since = frame - stroke.start as f32;
            if since < 0. {
                continue;
            }
            if let Some(outline) = ink(&stroke.line, ends(stroke, since)) {
                shapes.push(shape(false, false, vec![outline]));
            }
            // Corners of the drawn logo that no nib can reach.
            for fill in &stroke.fills {
                if frame >= fill.start as f32 {
                    shapes.push(shape(false, false, vec![fill.points.clone()]));
                }
            }
        }
        let since = frame - self.dot.start as f32;
        if since >= 0. {
            let scale = sample(&self.dot.scale, since);
            let [cx, cy] = self.dot.center;
            let grow = |[x, y]: &Point2| [mix(cx, *x, scale), mix(cy, *y, scale)];
            let dot = self.dot_shape.iter();
            let dot = dot.map(|c| c.iter().map(grow).collect()).collect();
            shapes.push(shape(false, true, dot));
        }
        let since = frame - self.thread.start as f32;
        if since >= 0.
            && let Some(outline) = ink(&self.thread.line, ends(&self.thread, since))
        {
            shapes.push(shape(true, false, vec![outline]));
        }
        shapes
    }
}

/// How far the logo has been written. It starts over only with a new screen.
#[derive(Default)]
pub struct Pen {
    frame: f32,
    seen: Option<Instant>,
}
impl Pen {
    /// The frame to paint, or None once the logo is finished.
    pub fn advance(&mut self, now: Instant, reduced: bool) -> Option<f32> {
        if reduced {
            self.frame = LOGO.frames as f32;
        } else if let Some(seen) = self.seen {
            // After a pause the pen goes on from where it was.
            let passed = now.saturating_duration_since(seen);
            self.frame += passed.min(Duration::from_millis(100)).as_secs_f32()
                * (LOGO.frames as f32 / LOGO.seconds);
        }
        self.seen = Some(now);
        (self.frame < LOGO.frames as f32).then_some(self.frame)
    }
}

pub fn wordmark(frame: Option<f32>, color: Rgba, thread: Rgba) -> impl IntoElement {
    let [left, top, width, height] = LOGO.view;
    let shown = 240.;
    let logo = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let scale = bounds.size.width / px(width);
            let place = |[x, y]: Point2| {
                bounds.origin + point(px((x - left) * scale), px((y - top) * scale))
            };
            for shape in LOGO.shapes(frame) {
                let mut path = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
                    fill_rule: if shape.even_odd {
                        FillRule::EvenOdd
                    } else {
                        FillRule::NonZero
                    },
                }));
                for contour in shape.contours {
                    let points: Vec<_> = contour.into_iter().map(place).collect();
                    path.add_polygon(&points, true);
                }
                if let Ok(path) = path.build() {
                    let color = if shape.thread { thread } else { color };
                    window.paint_path(path, color);
                }
            }
        },
    );
    div()
        .id("logo")
        .role(Role::Image)
        .aria_label("Akaito")
        .flex_none()
        .w(px(shown))
        .h(px(shown * height / width))
        .child(logo.size_full())
}

#[cfg(test)]
mod tests {
    use super::{Duration, Instant, LOGO, Pen, Point2};

    fn area(points: &[Point2]) -> f32 {
        let next = points.iter().cycle().skip(1);
        let twice: f32 = points
            .iter()
            .zip(next)
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum();
        twice.abs() / 2.
    }
    fn painted(frame: f32, thread: bool) -> f32 {
        let shapes = LOGO.shapes(Some(frame));
        let shapes = shapes.iter().filter(|s| s.thread == thread);
        shapes.flat_map(|s| &s.contours).map(|c| area(c)).sum()
    }

    #[test]
    fn the_ink_grows_on_every_frame_and_the_thread_comes_last() {
        let mut before = 0.;
        // One sixtieth at a time, until the last letter is closed.
        for frame in 2..350 {
            let now = painted(frame as f32, false);
            assert!(now > before - 2., "{frame}: {before} to {now}");
            assert!(now - before < 300., "{frame}: {before} to {now}");
            before = now;
        }
        assert_eq!(painted(240., true), 0.);
        assert!(painted(300., true) > 100.);
        let halfway = painted(200.5, false);
        assert!(painted(200., false) < halfway && halfway < painted(201., false));
    }

    #[test]
    fn ink_on_the_page_stays_where_it_is() {
        let thread = |frame: usize| -> Vec<Point2> {
            let shapes = LOGO.shapes(Some(frame as f32));
            let shapes = shapes.into_iter().filter(|s| s.thread);
            shapes.flat_map(|s| s.contours).flatten().collect()
        };
        let mut kept = 0;
        for frame in 300..LOGO.frames {
            let (before, after) = (thread(frame - 1), thread(frame));
            let tip = before.iter().fold(0f32, |x, p| x.max(p[0]));
            // The nib is at most 43 units long. Behind it nothing moves.
            for point in before.iter().filter(|p| p[0] < tip - 45.) {
                let gap = |p: &Point2| (p[0] - point[0]).hypot(p[1] - point[1]);
                let nearest = after.iter().map(gap).fold(f32::MAX, f32::min);
                assert!(nearest < 0.01, "{frame}: {point:?} moved {nearest}");
                kept += 1;
            }
        }
        assert!(kept > 1000);
    }

    #[test]
    fn the_pen_runs_once_and_does_not_skip() {
        let mut pen = Pen::default();
        let mut now = Instant::now();
        assert_eq!(pen.advance(now, false), Some(0.));
        // A pause in the middle does not skip ahead.
        now += Duration::from_secs(5);
        assert!(pen.advance(now, false).unwrap() < LOGO.frames as f32 / 20.);
        let mut frames = 0;
        while pen.advance(now, false).is_some() {
            now += Duration::from_millis(16);
            frames += 1;
        }
        // The pause counted for 100 ms.
        let seconds = 0.1 + frames as f32 * 0.016;
        assert!((seconds - LOGO.seconds).abs() < 0.05, "{seconds}");
        assert_eq!(pen.advance(now, false), None);
    }

    #[test]
    fn reduced_motion_shows_the_finished_logo_at_once() {
        let now = Instant::now();
        assert_eq!(Pen::default().advance(now, true), None);
        // Turning it on halfway finishes the logo.
        let mut pen = Pen::default();
        assert!(pen.advance(now, false).is_some());
        assert_eq!(pen.advance(now, true), None);
    }
}
