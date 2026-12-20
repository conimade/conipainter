use conipainter_core::project;
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = Path::new(&args[1]);
    let doc = project::load_project(path).expect("load");
    println!("doc {}x{} bg=0x{:08X} active={} layers={}", doc.width, doc.height, doc.bg_color, doc.active_layer_id, doc.layers.len());
    for l in &doc.layers {
        let mut count = 0usize;
        let mut minx = u32::MAX;
        let mut maxx = 0u32;
        let mut miny = u32::MAX;
        let mut maxy = 0u32;
        let mut painted = 0usize;
        for (coord, arc) in &l.tiles {
            count += 1;
            for y in 0..256usize {
                for x in 0..256usize {
                    let o = (y * 256 + x) * 4;
                    if arc.pixels[o + 3] > 0 {
                        painted += 1;
                        let gx = coord.x as u32 * 256 + x as u32;
                        let gy = coord.y as u32 * 256 + y as u32;
                        minx = minx.min(gx);
                        maxx = maxx.max(gx);
                        miny = miny.min(gy);
                        maxy = maxy.max(gy);
                    }
                }
            }
        }
        println!("layer {} '{}' bg={} vis={} op={} tiles={} painted={} bbox=({},{})-({},{})", l.id, l.name, l.is_background, l.is_visible, l.opacity, count, painted, minx, miny, maxx, maxy);
    }
    if args.len() > 2 {
        project::export_png(Path::new(&args[2]), &doc).expect("export");
        println!("exported {}", args[2]);
    }
}
