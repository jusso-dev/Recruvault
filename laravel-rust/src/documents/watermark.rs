//! Burns a repeating, semi-transparent diagonal label into every page of a PDF. The label carries
//! viewer identity and time, so a copy that escapes a view-only render is traceable. It's an
//! overlay, not rasterisation: the text underneath stays selectable. It deters and traces; it
//! isn't DRM.

use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, dictionary};

const FONT: &str = "RvWatermarkFont";
const STATE: &str = "RvWatermarkGs";

fn real(value: f32) -> Object {
    Object::Real(value.into())
}

fn page_size(doc: &Document, page_id: lopdf::ObjectId) -> (f32, f32) {
    let media_box = doc
        .get_dictionary(page_id)
        .ok()
        .and_then(|page| page.get(b"MediaBox").ok())
        .and_then(|value| value.as_array().ok())
        .map(|values| {
            values
                .iter()
                .filter_map(|v| v.as_float().ok().map(|f| f as f32))
                .collect::<Vec<_>>()
        });

    match media_box.as_deref() {
        Some([x0, y0, x1, y1]) => (x1 - x0, y1 - y0),
        _ => (612.0, 792.0),
    }
}

/// Escapes a label for a PDF literal string, dropping anything outside printable ASCII.
fn literal(label: &str) -> Vec<u8> {
    label
        .chars()
        .map(|c| if c == '·' { '-' } else { c })
        .filter(|c| c.is_ascii() && !c.is_ascii_control())
        .collect::<String>()
        .into_bytes()
}

pub fn stamp(bytes: &[u8], label: &str) -> lopdf::Result<Vec<u8>> {
    let mut doc = Document::load_mem(bytes)?;
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let state_id = doc.add_object(dictionary! { "Type" => "ExtGState", "ca" => real(0.22), "CA" => real(0.22) });
    let text = literal(label);
    let (cos, sin) = (std::f32::consts::FRAC_PI_4.cos(), std::f32::consts::FRAC_PI_4.sin());

    let pages: Vec<lopdf::ObjectId> = doc.get_pages().into_values().collect();
    for page_id in pages {
        add_font(&mut doc, page_id, font_id)?;
        doc.add_graphics_state(page_id, STATE, state_id)?;

        let (width, height) = page_size(&doc, page_id);
        let mut operations = vec![
            Operation::new("q", vec![]),
            Operation::new("gs", vec![Object::Name(STATE.into())]),
            Operation::new("rg", vec![real(0.5), real(0.5), real(0.5)]),
        ];
        let mut y = -80.0;
        while y < height + 160.0 {
            let mut x = -80.0;
            while x < width + 160.0 {
                operations.extend([
                    Operation::new("BT", vec![]),
                    Operation::new("Tf", vec![Object::Name(FONT.into()), real(16.0)]),
                    Operation::new(
                        "Tm",
                        vec![real(cos), real(sin), real(-sin), real(cos), real(x), real(y)],
                    ),
                    Operation::new("Tj", vec![Object::string_literal(text.clone())]),
                    Operation::new("ET", vec![]),
                ]);
                x += 320.0;
            }
            y += 150.0;
        }
        operations.push(Operation::new("Q", vec![]));

        doc.add_to_page_content(page_id, Content { operations })?;
    }

    let mut out = Vec::new();
    doc.save_to(&mut out)?;
    Ok(out)
}

fn add_font(doc: &mut Document, page_id: lopdf::ObjectId, font_id: lopdf::ObjectId) -> lopdf::Result<()> {
    let resources = doc.get_or_create_resources(page_id)?.as_dict_mut()?;
    if !resources.has(b"Font") {
        resources.set("Font", Dictionary::new());
    }

    let fonts_id = match resources.get(b"Font")? {
        Object::Reference(id) => Some(*id),
        _ => None,
    };
    let fonts = match fonts_id {
        Some(id) => doc.get_object_mut(id)?.as_dict_mut()?,
        None => doc
            .get_or_create_resources(page_id)?
            .as_dict_mut()?
            .get_mut(b"Font")?
            .as_dict_mut()?,
    };
    fonts.set(FONT, Object::Reference(font_id));
    Ok(())
}

#[cfg(test)]
mod tests {
    use lopdf::content::Content;
    use lopdf::{Document, Object, Stream, dictionary};

    fn blank_pdf() -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let content_id = doc.add_object(Stream::new(
            dictionary! {},
            Content { operations: vec![] }.encode().unwrap(),
        ));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id, "Contents" => content_id,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![page_id.into()], "Count" => 1 }),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn stamps_every_page_with_the_label() {
        let stamped = super::stamp(&blank_pdf(), "Recruvault · ada@example.com · Confidential").unwrap();
        let doc = Document::load_mem(&stamped).unwrap();
        let page = *doc.get_pages().values().next().unwrap();
        let content = String::from_utf8_lossy(&doc.get_page_content(page)).into_owned();

        assert!(content.contains("ada@example.com"));
        assert!(content.contains("RvWatermarkFont"));
    }
}
