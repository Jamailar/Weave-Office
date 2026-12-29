//! Share geometry for distant lines of large monospace files. TextEdit still
//! receives the complete, unmodified source and every character position.
//! Only the visible rows, caret and unusual lines need distinct glyph meshes.

use egui::emath::{GuiRounding, Rangef};
use egui::epaint::text::FontsView;
use egui::text::Galley;
use egui::{Color32, FontId, Id, Ui};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(crate) struct Viewport {
    y: Rangef,
    caret: usize,
}

impl Viewport {
    #[cfg(test)]
    pub(super) fn at(top: f32, caret: usize) -> Self {
        Self {
            y: Rangef::new(top, top + 460.0),
            caret,
        }
    }

    pub fn at_caret(self, caret: usize) -> Self {
        Self { caret, ..self }
    }

    pub fn new(ui: &Ui, id: Id) -> Option<Self> {
        // AccessKit builds its text runs from individual glyphs rather than
        // the buffer. It must always have all original glyphs.
        if ui.ctx().accesskit_node_builder(id, |_| ()).is_some() {
            return None;
        }
        let y = ui
            .clip_rect()
            .translate(-ui.next_widget_position().to_vec2())
            .y_range();
        (y.min.is_finite() && y.max.is_finite() && y.span() > 0.0).then_some(Self {
            // Allow for the text margin, overshooting glyphs and highlights.
            y: y.expand(80.0),
            caret: 0,
        })
    }
}

pub(super) struct Band {
    view: Viewport,
    bytes: Range<usize>,
    skipped: bool,
}

impl Band {
    pub fn new(view: Viewport) -> Self {
        Self {
            view: Viewport {
                y: view.y.expand(view.y.span().max(320.0)),
                ..view
            },
            bytes: 0..0,
            skipped: false,
        }
    }

    pub fn covers(&self, requested: Viewport) -> bool {
        !self.skipped
            || (self.view.y.min <= requested.y.min
                && requested.y.max <= self.view.y.max
                && (requested.caret == self.view.caret || self.bytes.contains(&requested.caret)))
    }
}

/// Bound the distinct shapes kept in the font cache. Long lines and complex
/// scripts use ordinary layout.
const MAX_COLUMNS: usize = 256;

pub(super) struct Geometry {
    unit: f32,
    font: FontId,
    rows: Vec<Option<Arc<Galley>>>,
    patterns: HashMap<String, Arc<Galley>>,
    pattern: String,
    top: f32,
}

impl Geometry {
    pub fn new(fonts: &mut FontsView<'_>, font: FontId) -> Self {
        // Applications can replace the monospace family. Check the actual
        // advances and heights before using spaces as column templates.
        let probe = fonts.layout_no_wrap((' '..='~').collect(), font.clone(), Color32::WHITE);
        let first = &probe.rows[0].glyphs[0];
        let uniform = probe.rows.len() == 1
            && probe.rows[0].glyphs.len() == 95
            && probe.rows[0].glyphs.iter().all(|g| {
                g.advance_width == first.advance_width
                    && g.font_face_height == first.font_face_height
                    && g.font_face_ascent == first.font_face_ascent
                    && !g.is_rtl()
            });
        Self {
            unit: if uniform { first.advance_width } else { 0.0 },
            font,
            rows: vec![None; MAX_COLUMNS + 1],
            patterns: HashMap::new(),
            pattern: String::new(),
            top: 0.0,
        }
    }

    pub fn template(
        &mut self,
        fonts: &mut FontsView<'_>,
        band: &mut Band,
        text: &str,
        range: Range<usize>,
        wrap_width: f32,
    ) -> Option<Arc<Galley>> {
        if self.top <= band.view.y.max && self.top + self.font.size * 3.0 >= band.view.y.min {
            if band.bytes.is_empty() {
                band.bytes.start = range.start;
            }
            band.bytes.end = range.end;
            return None;
        }
        if (range.start..=range.end).contains(&band.view.caret)
            || self.unit == 0.0
            || text.is_empty()
            || text.len() > MAX_COLUMNS
        {
            return None;
        }
        let row = if (text.len() + 1) as f32 * self.unit < wrap_width
            && text.bytes().all(|b| (b' '..=b'~').contains(&b))
        {
            let row = self.rows[text.len()].get_or_insert_with(|| {
                fonts.layout_no_wrap(" ".repeat(text.len()), self.font.clone(), Color32::WHITE)
            });
            Arc::clone(row)
        } else {
            let row = self.numbered_row(fonts, text, wrap_width)?;
            // A wrapped paragraph can start far above the viewport and
            // still have visible rows.
            if self.top < band.view.y.min
                && self.top + row.size().y + self.font.size >= band.view.y.min
            {
                return None;
            }
            row
        };
        band.skipped = true;
        Some(row)
    }

    /// Logs often contain a common message and varying order numbers,
    /// timestamps and quantities. Preserve every Han character and tab so
    /// fallback font metrics remain exact. Only fold fixed-width digits.
    fn numbered_row(
        &mut self,
        fonts: &mut FontsView<'_>,
        text: &str,
        wrap_width: f32,
    ) -> Option<Arc<Galley>> {
        self.pattern.clear();
        let mut has_number = false;
        for c in text.chars() {
            self.pattern.push(match c {
                '0'..='9' => {
                    has_number = true;
                    '0'
                }
                ' '..='~' | '\t' | '\u{4e00}'..='\u{9fff}' => c,
                _ => return None,
            });
        }
        if !has_number {
            return None;
        }
        if let Some(row) = self.patterns.get(&self.pattern) {
            return Some(Arc::clone(row));
        }
        if self.patterns.len() >= 128 {
            return None;
        }
        let mut galley = fonts.layout(
            self.pattern.clone(),
            self.font.clone(),
            Color32::TRANSPARENT,
            wrap_width,
        );
        // Avoid reserving GPU buffers for these glyphs during tessellation.
        // Transparent text also keeps this cache entry distinct from a real
        // row whose numbers happened to consist entirely of zeroes.
        let geometry = Arc::make_mut(&mut galley);
        for row in &mut geometry.rows {
            Arc::make_mut(&mut row.row).visuals = Default::default();
        }
        geometry.num_vertices = 0;
        geometry.num_indices = 0;
        geometry.mesh_bounds = egui::Rect::NOTHING;
        self.patterns
            .insert(self.pattern.clone(), Arc::clone(&galley));
        Some(galley)
    }

    pub fn advance(&mut self, paragraph: &Galley, pixels_per_point: f32) {
        // Match Galley::concat, including fractional monitor scaling.
        if let Some(last) = paragraph.rows.last() {
            self.top = (self.top + last.pos.y).round_to_pixels(pixels_per_point) + last.size.y;
        }
    }
}
