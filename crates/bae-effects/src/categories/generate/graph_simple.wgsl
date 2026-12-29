fn evaluate(p: vec2f) -> vec4f {
    var c: vec4f;
    if u.stage == 0u {
        c = src(p);
        if enabled(0u) { c = vec4f(graph_srgb(c.rgb), c.a); }
    } else {
        let uv = (p - vec2f(u.layer.xy)) / max(vec2f(u.layer.zw - u.layer.xy), vec2f(1.0));
        c = mix(u.values[2], u.values[3], graph_factor(uv));
    }
    if u.index != 0u { c = vec4f(vec3f(1.0) - c.rgb, c.a); }
    if enabled(0u) { c = vec4f(graph_linear(c.rgb), c.a); }
    return output(c.rgb, c.a);
}
