struct Crop {
    source: vec4f,
    destination: vec4f,
    viewport_and_scale: vec4f,
    paper_and_inset: vec4f,
}

@group(0) @binding(0) var<uniform> crop: Crop;
@group(0) @binding(1) var backdrop: texture_2d<f32>;
@group(0) @binding(2) var backdrop_sampler: sampler;

struct VertexOutput {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex fn vs(@builtin(vertex_index) index: u32) -> VertexOutput {
    let uv = vec2f(f32(index & 1u), f32(index >> 1u));
    let pixel = crop.destination.xy + uv * crop.destination.zw;
    let clip = pixel / crop.viewport_and_scale.xy * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0);
    return VertexOutput(vec4f(clip, 0.0, 1.0), uv);
}

@fragment fn fs(in: VertexOutput) -> @location(0) vec4f {
    let size = crop.destination.zw;
    let scale = crop.viewport_and_scale.z;
    let radius = crop.viewport_and_scale.w;
    let corner = abs((in.uv - 0.5) * size) - (size * 0.5 - radius);
    let distance = length(max(corner, vec2f(0.0))) + min(max(corner.x, corner.y), 0.0) - radius;
    let coverage = clamp(0.5 - distance, 0.0, 1.0);

    let inset = crop.paper_and_inset.w;
    let fit_box = max(size - 2.0 * inset, vec2f(1.0));
    let fit = min(fit_box.x / crop.source.z, fit_box.y / crop.source.w);
    let extent = crop.source.zw * fit;
    let local = in.uv * size - (size - extent) * 0.5;
    let edge = min(local, extent - local);
    let content = step(0.0, edge.x) * smoothstep(0.0, 1.5 * scale, edge.y);
    let source_pixel = crop.source.xy + clamp(local, vec2f(0.0), extent) / fit;
    let source_min = crop.source.xy + 0.5;
    let source_max = crop.source.xy + crop.source.zw - 0.5;
    let dimensions = vec2f(textureDimensions(backdrop));
    // Sample across each output pixel's footprint to soften downscaled text and images.
    var page = vec4f(0.0);
    for (var y = -1; y <= 1; y += 1) {
        for (var x = -1; x <= 1; x += 1) {
            let offset = vec2f(f32(x), f32(y)) / (3.0 * fit);
            let sample_pixel = clamp(source_pixel + offset, source_min, source_max);
            page += textureSampleLevel(backdrop, backdrop_sampler, sample_pixel / dimensions, 0.0);
        }
    }
    // The backdrop and output already share Rune's blend encoding.
    return mix(vec4f(crop.paper_and_inset.xyz, 1.0), page / 9.0, content) * coverage;
}
