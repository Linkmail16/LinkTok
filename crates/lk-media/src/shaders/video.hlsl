cbuffer Settings : register(b0) {
    float4 to_rgb[3];
    float4 place;
    float4 origin;
    float4 clip;
    float4 chroma_clip;
};
Texture2D<float>  luma   : register(t0);
Texture2D<float2> chroma : register(t1);
SamplerState smooth : register(s0);

struct Corner { float4 at : SV_Position; float2 uv : TEXCOORD0; };

Corner vertex(uint id : SV_VertexID) {
    float2 p = float2(id & 1, id >> 1) * 2;
    Corner o;
    o.at = float4(p.x * 2 - 1, 1 - p.y * 2, 0, 1);
    o.uv = place.xy * p.x + place.zw * p.y + origin.xy;
    return o;
}

float4 pixel(Corner i) : SV_Target {
    float2 p = clamp(i.uv, clip.xy, clip.zw);
    float4 yuv = float4(luma.Sample(smooth, p), chroma.Sample(smooth, clamp(p + origin.zw, chroma_clip.xy, chroma_clip.zw)), 1);
    return float4(dot(to_rgb[0], yuv), dot(to_rgb[1], yuv), dot(to_rgb[2], yuv), 1);
}
