use conipainter_core::brush::StrokePoint;
use conipainter_core::brush_studio::builtin_brushes;
use conipainter_core::document::Document;
use conipainter_core::tile::TILE_SIZE;

fn main() {
    let out_dir = std::env::temp_dir().join("conipainter_brush_audit");
    let _ = std::fs::remove_dir_all(&out_dir);
    std::fs::create_dir_all(&out_dir).unwrap();
    for desc in builtin_brushes() {
        let mut doc = Document::new(512, 512, 0xFFFF_FFFF);
        let size = desc.default_size;
        let color = 0xFFE02020u32;
        let first = StrokePoint { x: 80.0, y: 256.0, pressure: 1.0 };
        let res = doc.begin_stroke_v07(&desc, size, 1.0, color, first, 0.0, 0.0);
        let mut touched = 0usize;
        if let Ok(t) = res {
            touched += t.len();
            for i in 1..=24 {
                let x = 80.0 + (340.0 * i as f32 / 24.0);
                let y = 256.0 + (x - 80.0) * 0.12;
                touched += doc.stroke_to(StrokePoint { x, y, pressure: 1.0 }).len();
            }
            doc.end_stroke();
        }
        for _ in 0..60 { doc.tick_watercolor(1.0 / 30.0); }
        let _ = doc.bake_all_watercolor();
        let rgba = doc.composite_rgba();
        // save png
        let mut buf = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut buf, 512, 512);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&rgba).unwrap();
        }
        std::fs::write(out_dir.join(format!("{}.png", desc.uuid)), &buf).unwrap();
        // stats from active layer tiles
        let idx = doc.layer_index(doc.active_layer_id).unwrap();
        let layer = &doc.layers[idx];
        let mut n = 0u64;
        let mut asum = 0u64;
        let mut rs = 0u64; let mut gs = 0u64; let mut bs = 0u64;
        let mut minx = 9999i32; let mut maxx = -1i32; let mut miny = 9999i32; let mut maxy = -1i32;
        for (c, t) in &layer.tiles {
            for y in 0..TILE_SIZE { for x in 0..TILE_SIZE {
                let o = (y * TILE_SIZE + x) * 4;
                let a = t.pixels[o+3];
                if a > 8 {
                    n += 1; asum += a as u64;
                    rs += t.pixels[o] as u64; gs += t.pixels[o+1] as u64; bs += t.pixels[o+2] as u64;
                    let gx = c.x * TILE_SIZE as i32 + x as i32;
                    let gy = c.y * TILE_SIZE as i32 + y as i32;
                    minx = minx.min(gx); maxx = maxx.max(gx); miny = miny.min(gy); maxy = maxy.max(gy);
                }
            }}
        }
        println!("{:<20} sz={:>5.1} tex={:>3} n={:>6} amax/avg={:>3}/{:>3} bbox=({},{})-({},{}) h={:>3} rgb~{}/{}/{} tiles={} touched={} imp={}",
            desc.uuid, size, desc.dab_texture_id, n,
            0, if n>0 { asum/n } else { 0 },
            minx, miny, maxx, maxy, if maxy>=miny { maxy-miny+1 } else { 0 },
            if n>0 { rs/n } else { 0 }, if n>0 { gs/n } else { 0 }, if n>0 { bs/n } else { 0 },
            layer.tiles.len(), touched, layer.impasto_tiles.len());
    }
    println!("out={}", out_dir.display());
}
