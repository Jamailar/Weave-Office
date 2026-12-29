//! Capture a read-only PDF snapshot on the owning thread. Search on a
//! worker or in the CLI with a single renderer and one page of text at a time.
use super::{Hit, Scanner};
use pdfcraft_render::{DestView, PageRenderer, PageText, RenderConfig, RenderRequest, RequestKind};
use std::{
    ops::{ControlFlow, Range},
    sync::{Arc, Weak},
};

/// Retain neither the document nor its page text after the search ends.
#[derive(Clone, Debug)]
pub struct PdfAnchor {
    source: Weak<Vec<u8>>,
    glyphs: Range<usize>,
    start: [f32; 2],
}

impl PartialEq for PdfAnchor {
    fn eq(&self, other: &Self) -> bool {
        self.source.ptr_eq(&other.source)
            && self.glyphs == other.glyphs
            && self.start == other.start
    }
}

impl PdfAnchor {
    /// A reload, edit or undo can invalidate glyph indices. Only navigate
    /// if this is still the same version, with copy permission intact.
    pub fn position(
        &self,
        doc: &pdfcraft_engine::Document,
        page: usize,
        rotation: u16,
        padding: [f32; 2],
    ) -> Option<(Range<usize>, DestView)> {
        if !doc.allows_copying() || !self.source.ptr_eq(&Arc::downgrade(&doc.bytes)) {
            return None;
        }
        let info = doc.info.pages.get(page)?;
        // Leave some space before the first glyph even at high zoom.
        // The PDF can have both an intrinsic and an additional viewer rotation.
        let [left, above] = padding;
        let (dx, dy) = match rotation % 360 {
            90 => (-above, left),
            180 => (left, above),
            270 => (above, -left),
            _ => (-left, -above),
        };
        let [left, top] = info.xyz_for_view(Some(self.start[0] + dx), Some(self.start[1] + dy));
        Some((
            self.glyphs.clone(),
            DestView::Xyz {
                left,
                top,
                zoom: None,
            },
        ))
    }
}

pub struct PdfText {
    bytes: Arc<Vec<u8>>,
    password: Option<Arc<str>>,
    pages: usize,
}

impl PdfText {
    /// Apply the same copy permission as the engine's text_extract command.
    /// Do this before sharing any document data with a background worker.
    pub fn new(doc: &pdfcraft_engine::Document) -> Result<Self, String> {
        doc.check_copying().map_err(|e| e.to_string())?;
        Ok(Self {
            bytes: doc.bytes.clone(),
            password: doc.password.as_deref().map(Arc::from),
            pages: doc.info.pages.len(),
        })
    }

    pub fn scan(&self, scanner: &mut Scanner<'_>) -> Result<ControlFlow<()>, String> {
        let config = RenderConfig {
            password: self.password.clone(),
            ..Default::default()
        };
        let mut renderer = PageRenderer::new(self.bytes.clone(), config);
        for page in 0..self.pages {
            if (scanner.cancel)() {
                return Ok(ControlFlow::Break(()));
            }
            let result = renderer.render(RenderRequest {
                page,
                kind: RequestKind::Text,
                tile: None,
                scale: 1.0,
                tag: 0,
                preview: false,
            });
            if let Some(e) = result.error {
                return Err(format!("page {}: {e}", page + 1));
            }
            if let Some(text) = result.text {
                let first = scanner.matches.len();
                let flow = scanner.page(page, &text.plain_text());
                self.attach(&text, &mut scanner.matches[first..]);
                if flow.is_break() {
                    return Ok(flow);
                }
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    // PageText::plain_text inserts one byte between lines or words. Spaces
    // inferred by layout have no glyphs. A ligature can encode several
    // characters, even two separate hits. Walk both sequences only once.
    fn attach(&self, text: &PageText, hits: &mut [Hit]) {
        let mut hits = hits.iter_mut().peekable();
        let mut byte = 0;
        for (i, glyph) in text.glyphs.iter().enumerate() {
            if hits.peek().is_none() {
                break;
            }
            if i != 0 && (text.line_of[i - 1] != text.line_of[i] || text.space_before[i]) {
                byte += 1;
            }
            let end = byte + glyph.text.len();
            while let Some(hit) = hits.peek_mut() {
                if hit.range.start >= end {
                    break;
                }
                if hit.range.end > byte && end > byte {
                    let mark = hit.pdf_anchor.get_or_insert_with(|| {
                        Box::new(PdfAnchor {
                            source: Arc::downgrade(&self.bytes),
                            glyphs: i..i + 1,
                            start: [glyph.rect[0], glyph.rect[1]],
                        })
                    });
                    mark.glyphs.end = i + 1;
                }
                if hit.range.end > end {
                    break;
                }
                hits.next();
            }
            byte = end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdfcraft_render::TextGlyph;

    #[test]
    fn maps_utf8_ranges_to_glyphs_with_newlines_inferred_gaps_and_ligatures() {
        let pdf = PdfText {
            bytes: Arc::new(Vec::new()),
            password: None,
            pages: 1,
        };
        let text = PageText {
            glyphs: ["项", "ff", "a", "b", "📚"]
                .into_iter()
                .enumerate()
                .map(|(i, s)| TextGlyph {
                    text: s.to_owned(),
                    rect: [i as f32, 10., i as f32 + 1., 11.],
                    quad: [[0.; 2]; 4],
                    direction: [1., 0.],
                })
                .collect(),
            line_of: vec![0, 0, 1, 1, 1],
            space_before: vec![false, true, false, false, true],
        };
        let value = text.plain_text();
        assert_eq!(value, "项 ff\nab 📚");
        let marks = |q: &str| {
            let mut scanner = Scanner::new(q, true, false, 100);
            assert!(scanner.page(0, &value).is_continue());
            let mut matches = scanner.into_matches();
            pdf.attach(&text, &mut matches);
            matches
                .into_iter()
                .map(|h| h.pdf_anchor.map(|a| a.glyphs))
                .collect::<Vec<_>>()
        };
        assert_eq!(marks("f"), [Some(1..2), Some(1..2)]);
        assert_eq!(marks("f\na"), [Some(1..3)]);
        assert_eq!(marks(" "), [None, None]);
        assert_eq!(marks(" 📚"), [Some(4..5)]);
        assert_eq!(marks("ab "), [Some(2..4)]);
        assert_eq!(marks(&value), [Some(0..5)]);
    }
}
