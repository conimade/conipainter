use conipainter_core::brush_studio::builtin_brushes;
fn main() {
    for d in builtin_brushes() {
        println!("{} | {} | tex={} size={} round={} angle={} follow={} spacing={} count={} scatter={} taper={}/{} | sd={:?} od={:?} fd={:?} | grain={}/{} mode={} wet={} colorJ={}/{}/{} jitterA={} | blend={} resat={} | imp={} eraser={}",
            d.uuid, d.name, d.dab_texture_id, d.default_size, d.roundness, d.base_angle_deg, d.follow_stroke_dir,
            d.spacing_ratio, d.count_per_step, d.scatter_radius, d.taper_start, d.taper_end,
            (d.size_dynamics.pressure_weight,d.size_dynamics.speed_weight,d.size_dynamics.min_value),
            (d.opacity_dynamics.pressure_weight,d.opacity_dynamics.min_value),
            (d.flow_dynamics.pressure_weight,d.flow_dynamics.min_value),
            d.grain_enabled, d.grain_penetration, d.grain_blend_mode, d.wet_edge_strength,
            d.hue_jitter, d.saturation_jitter, d.brightness_jitter, d.angle_jitter,
            d.blend_enabled, d.blend.resaturation, d.impasto_depth, d.is_eraser);
    }
}
