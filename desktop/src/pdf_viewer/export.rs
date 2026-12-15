use anyhow::{Context, Result, ensure};
use hayro::{
    hayro_interpret::{
        TransformExt,
        kurbo::{Point, Rect},
    },
    hayro_syntax::Pdf,
};
use lopdf::{Document, Object, Stream, dictionary};
use notatnik_core::pdf::{Annotation, Mark};
use std::{collections::BTreeMap, sync::Arc};

pub(super) fn annotated_copy(bytes: Arc<Vec<u8>>, marks: &[Annotation]) -> Result<Vec<u8>> {
    let mut document = Document::load_mem(&bytes)?;
    ensure!(!document.is_encrypted(), "Encrypted PDF");
    let pdf = Pdf::new(bytes).map_err(|_| anyhow::anyhow!("Invalid PDF"))?;
    let pages = document.get_pages();
    let mut additions = BTreeMap::<_, Vec<Object>>::new();
    for annotation in marks {
        let page_id = *pages.get(&annotation.page).context("Missing PDF page")?;
        let page = pdf
            .pages()
            .get((annotation.page - 1) as usize)
            .context("Missing PDF page")?;
        let (width, height) = page.render_dimensions();
        let inverse = page.initial_transform(true).to_kurbo().inverse();
        let to_pdf =
            |[x, y]: [f32; 2]| inverse * Point::new((x * width).into(), (y * height).into());
        let mut appearance = String::new();
        let subtype;
        let mut annotation_data;
        let bounds;
        let resources;
        match &annotation.mark {
            Mark::Ink { points } => {
                subtype = "Ink";
                let path: Vec<_> = points.iter().copied().map(to_pdf).collect();
                let first = *path.first().context("Empty ink annotation")?;
                let weight = f64::from(width.min(height)) * 0.0035;
                appearance.push_str(&format!(
                    "0.17 0.36 0.78 RG {weight:.4} w 1 J 1 j\n{:.4} {:.4} m\n",
                    first.x, first.y
                ));
                let mut extent = Rect::from_points(first, first);
                for position in path.iter().skip(1) {
                    extent = extent.union_pt(*position);
                    appearance.push_str(&format!("{:.4} {:.4} l\n", position.x, position.y));
                }
                if path.len() == 1 {
                    appearance.push_str(&format!(
                        "{:.4} {:.4} l\n",
                        first.x + weight * 0.01,
                        first.y
                    ));
                }
                appearance.push_str("S\n");
                bounds = extent.inflate(weight, weight);
                annotation_data = dictionary! {
                    "InkList" => vec![Object::Array(path.iter().flat_map(|p| [real(p.x), real(p.y)]).collect())],
                    "BS" => dictionary! { "W" => real(weight) },
                    "C" => vec![Object::Real(0.17), Object::Real(0.36), Object::Real(0.78)],
                };
                resources = dictionary! {};
            }
            Mark::Highlight { rects } => {
                subtype = "Highlight";
                appearance.push_str("/Highlight gs 1 0.73 0.15 rg\n");
                let mut quads = Vec::new();
                let mut extent: Option<Rect> = None;
                for &[x0, y0, x1, y1] in rects {
                    let quad = [
                        to_pdf([x0, y0]),
                        to_pdf([x1, y0]),
                        to_pdf([x0, y1]),
                        to_pdf([x1, y1]),
                    ];
                    let rect = Rect::from_points(quad[0], quad[3]);
                    extent = Some(extent.map_or(rect, |extent| extent.union(rect)));
                    quads.extend(quad.iter().flat_map(|p| [real(p.x), real(p.y)]));
                    appearance.push_str(&format!(
                        "{:.4} {:.4} {:.4} {:.4} re\n",
                        rect.x0,
                        rect.y0,
                        rect.width(),
                        rect.height()
                    ));
                }
                appearance.push_str("f\n");
                bounds = extent.context("Empty highlight annotation")?;
                annotation_data = dictionary! {
                    "QuadPoints" => quads,
                    "C" => vec![Object::Real(1.0), Object::Real(0.73), Object::Real(0.15)],
                };
                resources = dictionary! {
                    "ExtGState" => dictionary! {
                        "Highlight" => dictionary! { "Type" => "ExtGState", "ca" => Object::Real(0.35), "BM" => "Multiply" },
                    },
                };
            }
        }
        let bbox = [bounds.x0, bounds.y0, bounds.x1, bounds.y1]
            .map(real)
            .to_vec();
        let form_id = document.add_object(Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => bbox.clone(), "Resources" => resources },
            appearance.into_bytes(),
        ));
        annotation_data.set("Type", "Annot");
        annotation_data.set("Subtype", subtype);
        annotation_data.set("Rect", bbox);
        annotation_data.set("F", 4);
        annotation_data.set("P", page_id);
        annotation_data.set("AP", dictionary! { "N" => form_id });
        let id = document.add_object(annotation_data);
        additions
            .entry(page_id)
            .or_default()
            .push(Object::Reference(id));
    }

    for (page_id, new_annotations) in additions {
        // A page may store its annotation array inline or indirectly.
        let page = document.get_dictionary(page_id)?;
        let mut annotations = match page.get(b"Annots") {
            Ok(existing) => {
                let (_, array) = document.dereference(existing)?;
                if array.is_null() {
                    Vec::new()
                } else {
                    array.as_array()?.clone()
                }
            }
            Err(_) => Vec::new(),
        };
        annotations.extend(new_annotations);
        document
            .get_dictionary_mut(page_id)?
            .set("Annots", annotations);
    }
    let mut result = Vec::new();
    document.save_to(&mut result)?;
    Ok(result)
}

fn real(value: f64) -> Object {
    Object::Real(value as f32)
}
