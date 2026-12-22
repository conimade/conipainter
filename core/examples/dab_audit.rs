use conipainter_core::brush::StrokePoint;
use conipainter_core::brush_studio::builtin_brushes;
use conipainter_core::document::Document;
use conipainter_core::tile::TILE_SIZE;

fn main() {
    for desc in builtin_brushes() {
        let mut doc = Document::new(256, 256, 0xFFFF_FFFF);
        let size = desc.default_size;
        let p = StrokePoint { x: 128.0, y: 128.0, pressure: 1.0 };
        let _ = doc.begin_stroke_v07(&desc, size, 1.0, 0xFF000000, p, 0.0, 0.0);
        doc.end_stroke();
        let idx = doc.layer_index(doc.active_layer_id).unwrap();
        let layer = &doc.layers[idx];
        let mut n=0u64; let mut amax=0u8; let mut asum=0u64;
        let mut minx=999i32; let mut maxx=-1i32; let mut miny=999i32; let mut maxy=-1i32;
        for (c,t) in &layer.tiles { for y in 0..TILE_SIZE { for x in 0..TILE_SIZE {
            let a = t.pixels[(y*TILE_SIZE+x)*4+3];
            if a > 8 { n+=1; asum += a as u64; amax=amax.max(a);
                let gx=c.x*TILE_SIZE as i32+x as i32; let gy=c.y*TILE_SIZE as i32+y as i32;
                minx=minx.min(gx); maxx=maxx.max(gx); miny=miny.min(gy); maxy=maxy.max(gy);
            }
        }}}
        let exp_r = size*0.5;
        println!("{} expD={:.1} amax={} avgA={:.0} n={} bbox_w={} h={} area/exp={:.2}",
            desc.uuid, size, amax, if n>0{asum/n}else{0}, n,
            if maxx>=minx {maxx-minx+1}else{0}, if maxy>=miny {maxy-miny+1}else{0},
            if n>0 { n as f32/(std::f32::consts::PI*exp_r*exp_r*desc.roundness.max(0.05)) } else {0.0});
    }
}
