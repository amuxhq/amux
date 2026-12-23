// Everything a window draws: a box with one of four things in it, within a
// rounded clip. The sums are those of `gui::cpu`, which is the plainer place
// to read them.

cbuffer Target : register(b0) {
    // Added to a place in the window to come to its place in the texture.
    float2 offset;
    float2 size;
    // How DirectWrite would thicken grey glyphs for this display.
    float4 gamma;
    float contrast;
    float3 unused;
};

Texture2D<float4> glyphs : register(t0);
Texture2D<float4> picture : register(t1);
SamplerState smooth : register(s0);

static const uint SHAPE = 0;
static const uint SHADOW = 1;
static const uint GLYPH = 2;
static const uint COLOUR_GLYPH = 3;
static const uint MASK = 4;
static const uint PICTURE = 5;

struct Box {
    // The pixels it can touch, as left, top, right, bottom.
    float4 reach : REACH;
    float4 at : AT;
    float4 radii : RADII;
    float4 clip : CLIP;
    float4 clip_radii : CLIP_RADII;
    float4 top : TOP;
    float4 bottom : BOTTOM;
    float4 edge : EDGE;
    // Where a glyph is in the glyph texture.
    float2 from : FROM;
    float border : BORDER;
    float soft : SOFT;
    uint kind : KIND;
};

struct Pixel {
    float4 place : SV_Position;
    nointerpolation float4 at : AT;
    nointerpolation float4 radii : RADII;
    nointerpolation float4 clip : CLIP;
    nointerpolation float4 clip_radii : CLIP_RADII;
    nointerpolation float4 top : TOP;
    nointerpolation float4 bottom : BOTTOM;
    nointerpolation float4 edge : EDGE;
    nointerpolation float2 from : FROM;
    nointerpolation float border : BORDER;
    nointerpolation float soft : SOFT;
    nointerpolation uint kind : KIND;
};

Pixel vertex(Box box, uint corner : SV_VertexID) {
    Pixel pixel;
    float2 here = float2(corner & 1 ? box.reach.z : box.reach.x,
                         corner & 2 ? box.reach.w : box.reach.y);
    float2 across = (here + offset) / size * 2 - 1;
    pixel.place = float4(across.x, -across.y, 0, 1);
    pixel.at = box.at;
    pixel.radii = box.radii;
    pixel.clip = box.clip;
    pixel.clip_radii = box.clip_radii;
    pixel.top = box.top;
    pixel.bottom = box.bottom;
    pixel.edge = box.edge;
    pixel.from = box.from;
    pixel.border = box.border;
    pixel.soft = box.soft;
    pixel.kind = box.kind;
    return pixel;
}

// How far outside the edge of a rounded box (x, y, width, height).
float outside(float4 box, float4 radii, float2 here) {
    float2 from = here - (box.xy + box.zw / 2);
    float radius = from.y < 0 ? (from.x < 0 ? radii.x : radii.y)
                              : (from.x < 0 ? radii.w : radii.z);
    radius = min(radius, min(box.z, box.w) / 2);
    float2 d = abs(from) - box.zw / 2 + radius;
    return min(max(d.x, d.y), 0) + length(max(d, 0)) - radius;
}

float erf(float x) {
    float t = 1 / (1 + 0.47047 * abs(x));
    float y = 1 - (0.3480242 * t - 0.0958798 * t * t + 0.7478556 * t * t * t) * exp(-x * x);
    return x < 0 ? -y : y;
}

float shadow(float4 box, float4 radii, float soft, float2 here) {
    float by = 1 / (soft * sqrt(2));
    float2 low = here - box.xy, high = box.xy + box.zw - here;
    float across = 0.5 * (erf(high.x * by) + erf(low.x * by));
    float down = 0.5 * (erf(high.y * by) + erf(low.y * by));
    float rounded = 0.5 * (1 - erf(outside(box, radii, here) * by));
    return min(across * down, rounded);
}

float4 over(float4 under, float4 top) {
    return top + under * (1 - top.a);
}

float4 multiplied(float4 color) {
    return float4(color.rgb * color.a, color.a);
}

// What Direct2D does with a grey glyph's coverage before it blends: light
// words on dark are thickened less than dark on light, and the display's
// gamma is made up for.
float thickened(float covered, float3 color) {
    float k = contrast * saturate(dot(color, float3(0.30, 0.59, 0.11) * -4) + 3);
    covered = covered * (k + 1) / (covered * k + 1);
    float light = dot(color, float3(0.25, 0.5, 0.25));
    return covered + covered * (1 - covered)
        * ((gamma.x * light + gamma.y) * covered + (gamma.z * light + gamma.w));
}

float4 pixel(Pixel it) : SV_Target {
    float2 here = it.place.xy - offset;
    float4 color;
    if (it.kind == SHAPE) {
        float4 fill = lerp(it.top, it.bottom, saturate((here.y - it.at.y) / it.at.w));
        color = multiplied(fill);
        float deep = -outside(it.at, it.radii, here);
        if (it.border > 0) {
            float4 edge = multiplied(it.edge);
            color = over(color, edge * (1 - saturate(deep - it.border + 0.5)));
        }
        color *= saturate(deep + 0.5);
    } else if (it.kind == SHADOW) {
        color = multiplied(it.top) * shadow(it.at, it.radii, it.soft, here);
    } else if (it.kind == GLYPH || it.kind == COLOUR_GLYPH) {
        float4 ink = glyphs.Load(int3(here - it.at.xy + it.from, 0));
        color = it.kind == GLYPH ? multiplied(it.top) * thickened(ink.a, it.top.rgb)
                                 : ink * it.top.a;
    } else {
        float4 ink = picture.Sample(smooth, (here - it.at.xy) / it.at.zw);
        color = it.kind == MASK ? multiplied(it.top) * ink.r : ink * it.top.a;
        color *= saturate(0.5 - outside(it.at, it.radii, here));
    }
    return color * saturate(0.5 - outside(it.clip, it.clip_radii, here));
}
