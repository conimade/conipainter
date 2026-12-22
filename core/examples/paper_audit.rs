use conipainter_core::paper::{texture_for, PaperId, PaperConfig, grain_mask, BrushGrainParams};
fn main() {
    for id in PaperId::ALL {
        let tex = texture_for(id, None).unwrap();
        let mut sum=0f64; let mut mn=255u8; let mut mx=0u8; let mut hist=[0usize;5];
        for &p in &tex.pixels { sum += p as f64; mn=mn.min(p); mx=mx.max(p); hist[(p as usize/52).min(4)]+=1; }
        let mean = sum / tex.pixels.len() as f64 / 255.0;
        // mask samples for penetration 0.3,0.5,0.8 at pressure 1.0
        let mut masks=[0f64;3];
        for (k,pen) in [0.3f32,0.5,0.8].iter().enumerate() {
            let params = BrushGrainParams{grain_enabled:true,grain_penetration:*pen,pressure_to_grain:0.5}.sanitized();
            let ps = conipainter_core::paper::PaperStroke::new(tex.clone(), PaperConfig::default(), params);
            let mut m=0f32; let mut cnt=0;
            for y in 0..64 { for x in 0..64 { m += ps.grain_mask_at(x as f32*8.0, y as f32*8.0, 1.0); cnt+=1; } }
            masks[k]=m as f64/cnt as f64;
        }
        println!("{:?} mean={:.3} min={} max={} hist={:?} meanMask(p=.3/.5/.8)={:.3}/{:.3}/{:.3}", id, mean, mn, mx, hist, masks[0], masks[1], masks[2]);
    }
}
