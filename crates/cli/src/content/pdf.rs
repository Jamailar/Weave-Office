//! Capture a read-only PDF snapshot on the owning thread. Search on a
//! worker or in the CLI with a single renderer and one page of text at a time.
use super::{Hit, Scanner};
use crate::error::CliError;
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
    pub fn current_page_only(&self, doc: &pdfcraft_engine::Document) -> bool {
        self.glyphs.is_empty()
            && doc.allows_copying()
            && self.source.ptr_eq(&Arc::downgrade(&doc.bytes))
    }

    /// A reload, edit or undo can invalidate glyph indices. Only navigate
    /// if this is still the same version, with copy permission intact.
    pub fn position(
        &self,
        doc: &pdfcraft_engine::Document,
        page: usize,
        rotation: u16,
        padding: [f32; 2],
    ) -> Option<(Range<usize>, DestView)> {
        if self.glyphs.is_empty()
            || !doc.allows_copying()
            || !self.source.ptr_eq(&Arc::downgrade(&doc.bytes))
        {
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
    pub(super) fn page_anchor(&self) -> PdfAnchor {
        PdfAnchor {
            source: Arc::downgrade(&self.bytes),
            glyphs: 0..0,
            start: [0.0, 0.0],
        }
    }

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

    fn renderer(&self) -> PageRenderer {
        let config = RenderConfig {
            password: self.password.clone(),
            ..Default::default()
        };
        PageRenderer::new(self.bytes.clone(), config)
    }

    fn extract(renderer: &mut PageRenderer, page: usize) -> Result<Arc<PageText>, String> {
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
        Ok(result.text.unwrap_or_default())
    }

    /// Keep at most one page of glyphs per renderer, regardless of the number
    /// of pages in the PDF. Only one string per worker waits in a queue. Reading
    /// the channels in turn preserves page and error order. Dropping the readers
    /// on any failure also releases writers blocked on a full channel.
    pub(crate) fn for_each_page(
        &self,
        consume: impl FnMut(usize, &str) -> Result<(), CliError>,
    ) -> Result<(), CliError> {
        let workers = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(8);
        self.extract_ordered(workers, consume)
    }

    fn extract_ordered(
        &self,
        workers: usize,
        mut consume: impl FnMut(usize, &str) -> Result<(), CliError>,
    ) -> Result<(), CliError> {
        use std::{sync::mpsc, thread};
        let failed = |e| CliError::new("engine", e);
        if self.pages < 8 || workers == 1 {
            let mut renderer = self.renderer();
            for page in 0..self.pages {
                let text = Self::extract(&mut renderer, page)
                    .map_err(failed)?
                    .plain_text();
                consume(page, &text)?;
            }
            return Ok(());
        }
        thread::scope(|scope| {
            let mut readers = Vec::with_capacity(workers);
            for first in 0..workers {
                let (tx, rx) = mpsc::sync_channel(1);
                readers.push(rx);
                thread::Builder::new().spawn_scoped(scope, move || {
                    let mut renderer = self.renderer();
                    for page in (first..self.pages).step_by(workers) {
                        let result =
                            Self::extract(&mut renderer, page).map(|text| text.plain_text());
                        let stop = result.is_err();
                        if tx.send(result).is_err() || stop {
                            return;
                        }
                    }
                })?;
            }
            for page in 0..self.pages {
                let result = readers[page % workers].recv().map_err(|_| {
                    CliError::new(
                        "engine",
                        format!("page {} extraction interrupted", page + 1),
                    )
                })?;
                consume(page, &result.map_err(failed)?)?;
            }
            Ok(())
        })
    }

    /// Preserve the separator between pages, including empty pages.
    pub(crate) fn write_text(&self, writer: &mut impl std::io::Write) -> Result<(), CliError> {
        self.for_each_page(|page, text| {
            if page != 0 {
                writer.write_all(b"\n\x0c\n")?;
            }
            writer.write_all(text.trim_end().as_bytes())?;
            Ok(())
        })
    }

    pub fn scan(&self, scanner: &mut Scanner<'_>) -> Result<ControlFlow<()>, String> {
        let mut renderer = self.renderer();
        for page in 0..self.pages {
            if (scanner.cancel)() {
                return Ok(ControlFlow::Break(()));
            }
            let text = Self::extract(&mut renderer, page)?;
            let first = scanner.matches.len();
            let flow = scanner.page(page, &text.plain_text());
            self.attach(&text, &mut scanner.matches[first..]);
            if flow.is_break() {
                return Ok(flow);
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
    fn a_failed_consumer_stops_serial_and_parallel_extraction_on_the_same_page() {
        use crate::{Doc, Kind, edit};
        let mut doc = Doc::blank(Kind::Pdf, None).unwrap();
        for _ in 0..23 {
            edit::add(
                &mut doc,
                "/",
                "page",
                &edit::Position::Before("/page[1]".into()),
                &serde_json::Map::new(),
            )
            .unwrap();
        }
        let source = doc.pdf_text().unwrap();
        for workers in [1, 2, 3, 8] {
            let mut seen = Vec::new();
            let failure = source
                .extract_ordered(workers, |index, text| {
                    assert!(text.is_empty());
                    seen.push(index);
                    if index == 4 {
                        return Err(CliError::new("io", "destination full"));
                    }
                    Ok(())
                })
                .unwrap_err();
            assert_eq!(failure.code, "io");
            assert_eq!(seen, [0, 1, 2, 3, 4]);
        }
        let mut bytes = Vec::new();
        source.write_text(&mut bytes).unwrap();
        assert_eq!(bytes, b"\n\x0c\n".repeat(23));
    }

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
