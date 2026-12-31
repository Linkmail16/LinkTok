cbuffer Settings : register(b0) {
    float4 to_rgb[3];
    float4 place;
    float4 origin;
    float4 clip;
    float4 chroma_clip;
    float4 curve;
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

float4 pixel_hdr(Corner i) : SV_Target {
    float3 e = saturate(pixel(i).rgb);
    float3 light;
    if (curve.x < 1.5) {
        float3 scene = e <= 0.5 ? e * e / 3 : (exp((e - 0.5599107) / 0.17883277) + 0.28466892) / 12;
        light = scene * (1000.0 / 203 * pow(max(dot(scene, float3(0.2627, 0.678, 0.0593)), 1e-6), 0.2));
    } else {
        float3 p = pow(e, 1 / 78.84375);
        light = 10000.0 / 203 * pow(max(p - 0.8359375, 0) / (18.8515625 - 18.6875 * p), 1 / 0.1593017578125);
    }
    float top = max(light.r, max(light.g, light.b));
    light *= (1 + top * (0.203 * 0.203)) / (1 + top);
    float3 near = float3(dot(light, float3(1.660491, -0.587641, -0.07285)), dot(light, float3(-0.12455, 1.1329, -0.008349)),
        dot(light, float3(-0.018151, -0.100579, 1.11873)));
    return float4(pow(saturate(near), 1 / 2.2), 1);
}
