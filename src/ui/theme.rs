//! Colours. Light and dark pairs that follow Windows, plus the system accent.

use crate::storage::settings::ThemeChoice;

/// 0xRRGGBB and an opacity.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Col(pub u32, pub f32);

impl Col {
    pub fn alpha(self, a: f32) -> Col {
        Col(self.0, self.1 * a)
    }
    /// The colour `t` of the way to `o`.
    pub fn mix(self, o: Col, t: f32) -> Col {
        let ch = |s: u32| (super::anim::mix((self.0 >> s & 0xff) as f32, (o.0 >> s & 0xff) as f32, t).round() as u32) << s;
        Col(ch(16) | ch(8) | ch(0), super::anim::mix(self.1, o.1, t))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Theme {
    pub dark: bool,
    /// The frame where Mica isn't available.
    pub frame: Col,
    pub page: Col,
    pub panel: Col,
    pub text: Col,
    pub dim: Col,
    pub field: Col,
    pub hover: Col,
    pub selected: Col,
    pub line: Col,
    pub accent: Col,
    pub live: Col,
    pub paused: Col,
    pub warn: Col,
}

impl Theme {
    /// Light or dark as chosen in Settings, or like Windows.
    pub fn of(choice: ThemeChoice) -> Theme {
        let accent = super::win::accent();
        let dark = match choice {
            ThemeChoice::System => super::win::system_is_dark(),
            c => c == ThemeChoice::Dark,
        };
        if dark {
            Theme {
                dark: true,
                frame: Col(0x202020, 1.0),
                page: Col(0x1b1b1b, 1.0),
                panel: Col(0x262626, 1.0),
                text: Col(0xf2f2f2, 1.0),
                dim: Col(0xf2f2f2, 0.62),
                field: Col(0x2d2d2d, 1.0),
                hover: Col(0xffffff, 0.07),
                selected: Col(0xffffff, 0.11),
                line: Col(0xffffff, 0.12),
                accent: Col(readable(accent, true), 1.0),
                live: Col(0x6ccb8b, 1.0),
                paused: Col(0xe5b567, 1.0),
                warn: Col(0xff8a7a, 1.0),
            }
        } else {
            Theme {
                dark: false,
                frame: Col(0xf0f0f0, 1.0),
                page: Col(0xffffff, 1.0),
                panel: Col(0xfafafa, 1.0),
                text: Col(0x1a1a1a, 1.0),
                dim: Col(0x1a1a1a, 0.65),
                field: Col(0xfdfdfd, 1.0),
                hover: Col(0x000000, 0.05),
                selected: Col(0xffffff, 0.75),
                line: Col(0x000000, 0.12),
                accent: Col(readable(accent, false), 1.0),
                live: Col(0x1f8a4c, 1.0),
                paused: Col(0x9a6200, 1.0),
                warn: Col(0xc0392b, 1.0),
            }
        }
    }
}

impl Theme {
    /// The hairline round something that floats over the page, solid enough to stand on any page.
    pub fn edge(&self) -> Col {
        self.panel.mix(self.text, if self.dark { 0.22 } else { 0.18 })
    }
    /// All colours `t` of the way to those of `o`.
    pub fn mix(&self, o: &Theme, t: f32) -> Theme {
        let m = |f: fn(&Theme) -> Col| f(self).mix(f(o), t);
        Theme {
            dark: o.dark,
            frame: m(|t| t.frame),
            page: m(|t| t.page),
            panel: m(|t| t.panel),
            text: m(|t| t.text),
            dim: m(|t| t.dim),
            field: m(|t| t.field),
            hover: m(|t| t.hover),
            selected: m(|t| t.selected),
            line: m(|t| t.line),
            accent: m(|t| t.accent),
            live: m(|t| t.live),
            paused: m(|t| t.paused),
            warn: m(|t| t.warn),
        }
    }
}

/// Moves an accent towards white or black until it stands out from the background.
fn readable(rgb: u32, dark: bool) -> u32 {
    let ch = |c: u32, s: u32| (c >> s & 0xff) as f32;
    let lum = |c| 0.299 * ch(c, 16) + 0.587 * ch(c, 8) + 0.114 * ch(c, 0);
    let mut c = rgb;
    for _ in 0..8 {
        if (dark && lum(c) >= 130.0) || (!dark && lum(c) <= 150.0) {
            break;
        }
        let to = if dark { 255.0 } else { 0.0 };
        let mix = |s| ((ch(c, s) * 0.85 + to * 0.15) as u32) << s;
        c = mix(16) | mix(8) | mix(0);
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_blend() {
        let (l, d) = (Theme::of(ThemeChoice::Light), Theme::of(ThemeChoice::Dark));
        assert!(!l.dark && d.dark);
        assert_eq!((l.mix(&d, 0.0).text, l.mix(&d, 1.0).text), (l.text, d.text));
        assert_eq!(Col(0x000000, 0.0).mix(Col(0xffffff, 1.0), 0.5), Col(0x808080, 0.5));
    }

    #[test]
    fn accents_stay_visible() {
        assert_eq!(readable(0x0078d4, false), 0x0078d4);
        assert!(readable(0x101010, true) > 0x707070);
        assert!(readable(0xffffff, false) < 0xb0b0b0);
    }
}
