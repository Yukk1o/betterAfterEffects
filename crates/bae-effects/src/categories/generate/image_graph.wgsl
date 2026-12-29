// Gradient math adapted from Kilonova motion-graph/gradient.wgsl (MIT).
// The sampled pass supplies pixel centres in the current render grid.
fn graph_factor(uv: vec2f) -> f32 {
    let start = u.values[1].xy;
    let axis = u.values[1].zw - start;
    let span = dot(axis, axis);
    if span <= 1.0e-12 { return 0.0; }
    let delta = uv - start;
    var t = dot(delta, axis) / span;
    if u.stage == 2u {
        t = length(delta) / sqrt(span);
    } else if u.stage == 3u {
        if dot(delta, delta) <= 1.0e-12 { return 0.0; }
        let angle = atan2(axis.x * delta.y - axis.y * delta.x, dot(axis, delta));
        t = fract(angle / 6.283185307179586 + 1.0);
    }
    return pow(saturate(t), clamp(value(4u), 0.001, 1000.0));
}

fn graph_srgb(c: vec3f) -> vec3f {
    let v = abs(c);
    return sign(c) * select(1.055 * pow(v, vec3f(1.0/2.4)) - 0.055,
                            v * 12.92, v <= vec3f(0.0031308));
}

fn graph_linear(c: vec3f) -> vec3f {
    let v = abs(c);
    return sign(c) * select(pow((v + 0.055) / 1.055, vec3f(2.4)),
                            v / 12.92, v <= vec3f(0.04045));
}


// Coordinate transform adapted from Kilonova motion-graph/uv_mapping.wgsl (MIT).
fn graph_mapping(uv: vec2f, shift: vec2f, degrees_in: f32, scale: vec2f, pivot: vec2f) -> vec2f {
    let v = (uv - pivot) * scale;
    let angle = radians(degrees_in);
    let axis = vec2f(cos(angle), sin(angle));
    return clamp(v.x * axis + v.y * vec2f(-axis.y, axis.x) + pivot + shift,
                 vec2f(-1e12), vec2f(1e12));
}

fn graph_input(p: vec2f) -> vec4f {
    // Interpolate coverage and premultiplied RGB together, including at the
    // transparent border. Only then convert back to the graph's straight RGB.
    let img = u.images[0];
    let q = (p - img.origin) * img.scale;
    if any(q <= vec2f(-0.5)) || any(q >= vec2f(img.size) + 0.5) { return vec4f(0.0); }
    let c = fx_unpremult(fx_bilinear(input_tex, img, p, false));
    return select(c, vec4f(graph_srgb(c.rgb), c.a), enabled(0u));
}
fn graph_output(c: vec4f) -> vec4f {
    return output(select(c.rgb, graph_linear(c.rgb), enabled(0u)), c.a);
}
