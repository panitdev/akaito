//! web/src/styles.css, with the v-frame overrides from view.css.
use gpui::*;
use std::borrow::Cow;
pub const S1: f32 = 4.;
pub const S2: f32 = 8.;
pub const S3: f32 = 12.;
pub const S4: f32 = 16.;
pub const S5: f32 = 24.;
pub const S6: f32 = 32.;
pub const R1: f32 = 12.;
pub const R2: f32 = 16.;
pub const R3: f32 = 22.;
pub const PILL: f32 = 999.;
pub const HEADER: f32 = 52.;
pub const FAST: f32 = 90.;
pub const INPUT_SIZE: f32 = 16.;
pub const SANS: &str = "Pretendard";
pub const MONO: &str = "Geist Mono";
pub type Type = (f32, f32, f32);
pub const TITLE: Type = (20., 28., 600.);
pub const STRONG: Type = (14., 20., 600.);
pub const TEXT: Type = (14., 22., 400.);
pub const BODY: Type = (15., 22., 400.);
pub const QUIET: Type = (13., 20., 400.);
pub const TINY: Type = (12., 16., 500.);
pub const HEADING: Type = (17., 28., 600.);
pub fn install_fonts(cx: &mut App) {
    // Match the antialiased text on the web, including on RGB subpixel displays.
    cx.set_text_rendering_mode(TextRenderingMode::Grayscale);
    let fonts: &[&'static [u8]] = &[
        include_bytes!("../../assets/Pretendard-Regular.ttf"),
        include_bytes!("../../assets/Pretendard-Medium.ttf"),
        include_bytes!("../../assets/Pretendard-SemiBold.ttf"),
        include_bytes!("../../assets/Pretendard-Bold.ttf"),
        // Static wght=500 instance of Geist Mono. The Linux renderer
        // selects faces by weight but loads variable outlines at Regular.
        include_bytes!("../../assets/GeistMono.ttf"),
    ];
    cx.text_system()
        .add_fonts(fonts.iter().copied().map(Cow::Borrowed).collect())
        .expect("load bundled fonts");
}
pub trait Typography: Styled {
    fn ty(self, (size, line, weight): Type) -> Self {
        self.font_family(SANS)
            .text_size(px(size))
            .line_height(px(line))
            .font_weight(FontWeight(weight))
    }
}
impl<T: Styled> Typography for T {}

// Convert OKLCH through linear sRGB before applying the display transfer function.
pub fn oklch(light: f32, chroma: f32, hue: f32) -> Rgba {
    let (sin, cos) = hue.to_radians().sin_cos();
    let (a, b) = (chroma * cos, chroma * sin);
    let l = (light + 0.39633778 * a + 0.21580376 * b).powi(3);
    let m = (light - 0.105561346 * a - 0.06385417 * b).powi(3);
    let s = (light - 0.08948418 * a - 1.2914855 * b).powi(3);
    let channel = |x: f32| {
        if x <= 0.0031308 {
            12.92 * x.max(0.)
        } else {
            1.055 * x.min(1.).powf(1. / 2.4) - 0.055
        }
    };
    Rgba {
        r: channel(4.0767417 * l - 3.3077116 * m + 0.23096994 * s),
        g: channel(-1.268438 * l + 2.6097574 * m - 0.34131938 * s),
        b: channel(-0.0041960863 * l - 0.7034186 * m + 1.7076147 * s),
        a: 1.,
    }
}
#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Rgba,
    pub ink: Rgba,
    pub card: Rgba,
    pub muted: Rgba,
    pub sub: Rgba,
    pub border: Rgba,
    pub side: Rgba,
    pub primary: Rgba,
    pub inverse: Rgba,
    pub thread: Rgba,
    pub attention: Rgba,
    pub attention_bg: Rgba,
    pub done: Rgba,
    pub press: Rgba,
    pub you: Rgba,
    pub line: Rgba,
    pub mark_l: f32,
    pub tint_l: f32,
    pub tint_c: f32,
}
impl Palette {
    pub fn new(dark: bool) -> Self {
        let pick = |x, y| if dark { y } else { x };
        let base = |a, b, c, d| oklch(pick(a, c), pick(b, d), 20.);
        Self {
            bg: base(0.995, 0.001, 0.175, 0.008),
            ink: base(0.19, 0.012, 0.95, 0.004),
            card: base(1., 0., 0.215, 0.009),
            muted: base(0.965, 0.003, 0.235, 0.009),
            sub: base(0.5, 0.012, 0.7, 0.01),
            border: base(0.925, 0.004, 0.285, 0.01),
            side: base(0.975, 0.003, 0.15, 0.008),
            primary: base(0.23, 0.012, 0.94, 0.004),
            inverse: base(0.99, 0., 0.2, 0.012),
            thread: oklch(pick(0.57, 0.69), pick(0.21, 0.19), 22.),
            attention: oklch(pick(0.5, 0.84), pick(0.1, 0.12), pick(70., 85.)),
            attention_bg: oklch(pick(0.975, 0.24), pick(0.025, 0.03), pick(85., 80.)),
            done: oklch(pick(0.5, 0.76), pick(0.1, 0.13), 155.),
            press: base(0.94, 0.004, 0.28, 0.01),
            you: oklch(pick(0.95, 0.28), pick(0.03, 0.045), 262.),
            line: base(
                0.925 * 0.94 + 0.19 * 0.06,
                0.004 * 0.94 + 0.012 * 0.06,
                0.285 * 0.94 + 0.95 * 0.06,
                0.01 * 0.94 + 0.004 * 0.06,
            ),
            mark_l: pick(0.52, 0.6),
            tint_l: pick(0.95, 0.28),
            tint_c: pick(0.03, 0.045),
        }
    }
}
