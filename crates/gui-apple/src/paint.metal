#include <metal_stdlib>
using namespace metal;

// Places are in pixels from the top left; colours are sRGB as they stand.

struct Paint {
    float4 clip;
    float4 clip_radii;
    float4 at;
    float4 radii;
    float4 top;
    float4 bottom;
    float4 edge;
    float border;
    float soft;
    float2 unused;
};

enum Kind : uint { shape = 0, shadow = 1, mask = 2, colour = 3, own_mask = 4, own_colour = 5, emoji = 6 };

struct Quad {
    float4 at;
    float4 from;
    uint paint;
    uint kind;
    uint2 unused;
};

struct Corner {
    float4 position [[position]];
    float2 place;
    float2 texel;
    uint paint [[flat]];
    uint kind [[flat]];
};

vertex Corner corner(
    uint vertex_id [[vertex_id]], uint instance [[instance_id]], constant Quad *quads [[buffer(0)]],
    constant float4 &shows [[buffer(2)]]) {
    constant Quad &quad = quads[instance];
    float2 unit = float2(vertex_id & 1, vertex_id >> 1);
    Corner out;
    out.place = quad.at.xy + unit * quad.at.zw;
    out.position = float4((out.place - shows.xy) / shows.zw * float2(2, -2) + float2(-1, 1), 0, 1);
    out.texel = quad.from.xy + unit * quad.from.zw;
    out.paint = quad.paint;
    out.kind = quad.kind;
    return out;
}

// gui::geom::Round::distance.
static float outside(float4 rect, float4 radii, float2 place) {
    float2 from = place - rect.xy - rect.zw / 2;
    float radius = from.y < 0 ? (from.x < 0 ? radii.x : radii.y) : (from.x < 0 ? radii.w : radii.z);
    radius = min(radius, min(rect.z, rect.w) / 2);
    float2 past = abs(from) - rect.zw / 2 + radius;
    return min(max(past.x, past.y), 0.0) + length(max(past, 0.0)) - radius;
}

static float4 over(float4 above, float4 below) { return above + below * (1 - above.a); }

static float2 erf2(float2 x) {
    float2 s = sign(x), a = abs(x);
    x = 1 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    x *= x;
    return s - s / (x * x);
}

// How much of a rounded box blurred by a Gaussian lies at one place: across
// in closed form, down in steps.
static float blurred(float4 rect, float4 radii, float soft, float2 place) {
    float2 half_size = rect.zw / 2;
    float2 from = place - rect.xy - half_size;
    float radius = from.y < 0 ? (from.x < 0 ? radii.x : radii.y) : (from.x < 0 ? radii.w : radii.z);
    radius = min(radius, min(half_size.x, half_size.y));
    float start = max(from.y - half_size.y, -3 * soft), end = min(from.y + half_size.y, 3 * soft);
    if (start >= end) return 0;
    const int steps = 8;
    float step = (end - start) / steps, sum = 0;
    for (int at = 0; at < steps; at++) {
        float y = start + (at + 0.5) * step;
        float corner = min(half_size.y - radius - abs(from.y - y), 0.0);
        float wide = half_size.x - radius + sqrt(max(0.0, radius * radius - corner * corner));
        float2 ends = 0.5 + 0.5 * erf2((from.x + float2(-wide, wide)) * (sqrt(0.5) / soft));
        sum += (ends.y - ends.x) * exp(-y * y / (2 * soft * soft)) / (sqrt(2 * M_PI_F) * soft) * step;
    }
    return sum;
}

fragment float4 colour_of(
    Corner in [[stage_in]], constant Paint *paints [[buffer(0)]], texture2d<float> masks [[texture(0)]],
    texture2d<float> colours [[texture(1)]], texture2d<float> own [[texture(2)]]) {
    constexpr sampler exact(coord::pixel, filter::nearest);
    constexpr sampler smooth(coord::normalized, filter::linear, address::clamp_to_edge);
    constant Paint &paint = paints[in.paint];
    float shown = saturate(0.5 - outside(paint.clip, paint.clip_radii, in.place));
    switch (in.kind) {
    case shape: {
        float away = outside(paint.at, paint.radii, in.place);
        float4 fill = mix(paint.top, paint.bottom, saturate((in.place.y - paint.at.y) / paint.at.w));
        float whole = saturate(0.5 - away), inner = saturate(0.5 - away - paint.border);
        float4 edge = paint.border > 0 ? paint.edge * (1 - inner) : 0;
        return over(float4(paint.edge.rgb, 1) * edge.a, float4(fill.rgb, 1) * fill.a) * whole * shown;
    }
    case shadow:
        return float4(paint.top.rgb, 1) * paint.top.a * blurred(paint.at, paint.radii, paint.soft, in.place) * shown;
    case mask:
        return float4(paint.top.rgb, 1) * paint.top.a * masks.sample(exact, in.texel).r * shown;
    case colour:
        return colours.sample(exact, in.texel) * float4(paint.top.rgb, 1) * paint.top.a * shown;
    case emoji:
        return colours.sample(exact, in.texel) * paint.top.a * shown;
    case own_mask:
    case own_colour: {
        shown *= saturate(0.5 - outside(paint.at, paint.radii, in.place));
        float4 c = own.sample(smooth, in.texel);
        if (in.kind == own_mask) c = float4(c.r);
        return c * float4(paint.top.rgb, 1) * paint.top.a * shown;
    }
    }
    return 0;
}
