use conipainter_core::brush::StrokePoint;
use conipainter_core::brush_studio::builtin_brushes;
use conipainter_core::document::Document;

fn run(desc: &conipainter_core::brush_studio::BrushDescriptor, name: &str) {
    let mut doc = Document::new(512, 512, 0xFFFF_FFFF);
    let first = StrokePoint { x: 80.0, y: 256.0, pressure: 1.0 };
    doc.begin_stroke_v07(desc, desc.default_size, 1.0, 0xFF000000, first, 0.0, 0.0).unwrap();
    for i in 1..=40 {
        let x = 80.0 + 340.0 * i as f32 / 40.0;
        doc.stroke_to(StrokePoint { x, y: 256.0, pressure: 1.0 });
    }
    doc.end_stroke();
    let rgba = doc.composite_rgba();
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, 512, 512);
        enc.set_color(png::ColorType::Rgba); enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap(); w.write_image_data(&rgba).unwrap();
    }
    let out = std::env::temp_dir().join(format!("ink08_{}.png", name));
    std::fs::write(&out, &buf).unwrap();
    println!("{}", out.display());
}
fn main() {
    let mut d = builtin_brushes().into_iter().find(|b| b.uuid == "builtin-ink-08").unwrap();
    d.grain_enabled = false;
    run(&d, "nogra");
    let d2 = builtin_brushes().into_iter().find(|b| b.uuid == "builtin-ink-08").unwrap();
    run(&d2, "grain");
    let mut d3 = d2.clone();
    d3.grain_penetration = 0.75;
    run(&d3, "grain75");
}
