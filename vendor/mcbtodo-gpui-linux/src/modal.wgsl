// mcbtodo modal backdrop. Two separable Gaussian passes, sigma 2 logical px.
// Pair adjacent samples with bilinear filtering, including at fractional DPI.
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var filtering: sampler;
struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) axis: vec2<f32>,
    @location(1) @interpolate(flat) sigma: f32,
}
@vertex fn vertex(@builtin(vertex_index) i:u32, @builtin(instance_index) pass_id:u32) -> Vertex {
    let pos = array(vec2(-1.,-1.),vec2(3.,-1.),vec2(-1.,3.));
    let axis = select(vec2(1.,0.),vec2(0.,1.),(pass_id & 1u) == 1u);
    return Vertex(vec4(pos[i],0.,1.), axis, f32(pass_id >> 1u) / 32.);
}
@fragment fn fragment(v: Vertex) -> @location(0) vec4<f32> {
    let step = 1. / vec2<f32>(textureDimensions(source));
    let uv = v.position.xy * step;
    var color = textureSampleLevel(source, filtering, uv, 0.);
    var total = 1.;
    for (var i = 1.; i < 3. * v.sigma; i += 2.) {
        let x = vec2(i, i + 1.) / v.sigma;
        let w = exp(-0.5 * x * x);
        let pair = w.x + w.y;
        let d = v.axis * step * (i + w.y / pair);
        color += pair * (textureSampleLevel(source,filtering,uv+d,0.) +
                         textureSampleLevel(source,filtering,uv-d,0.));
        total += 2. * pair;
    }
    return color / total;
}
