#version 300 es
// Colossus mist-pillar prototype, WebGL2 port of proto.wgsl (same math, same uniform lanes).
//  v0: resolution.xy, time, hitAge       v1: camPos.xyz, fovY
//  v2: camTarget.xyz, cliffHeight        v3: hover, bubbleRadius, pillarTopRadius, pillarFootRadius
//  v4: flow, density, groundSpread, lean v5: colossusX, colossusVelX, noiseScale, rippleSpeed
//  v6: tint.rgb, lanceOn                 v7: lanceTime, smallUnitsOn, mediaReady, foeReady
//  v8: backdrop(own).rgb, glassMode(0 game, 1 natural)   v9: backdrop(foe).rgb, keyThreshold
//  v10: filmNm, filmVariation, reflectionStrength, teamCue  v11: lensWarp, unused x3
precision highp float;
uniform vec4 v[12];
uniform sampler2D media_tex;
uniform sampler2D foe_tex;
out vec4 outColor;

#define RES v[0].xy
#define NOW v[0].z
#define HIT_AGE v[0].w
#define CLIFF_H v[2].w
#define HOVER v[3].x
#define BUB_R v[3].y
#define TOP_R v[3].z
#define BOT_R v[3].w
#define FLOW v[4].x
#define DENS v[4].y
#define SPREAD v[4].z
#define LEAN v[4].w
#define COL_X v[5].x
#define VEL_X v[5].y
#define NSCALE v[5].z
#define RIP_SPD v[5].w
#define TINT v[6].xyz
#define LANCE_ON (v[6].w > 0.5)
#define LANCE_T v[7].x
#define SMALL_ON (v[7].y > 0.5)
#define MEDIA_READY (v[7].z > 0.5)
#define FOE_READY (v[7].w > 0.5)
#define NATURAL (v[8].w > 0.5)
#define KEY v[9].w
#define FILM_NM v[10].x
#define FILM_VAR v[10].y
#define ENV_K v[10].z
#define TEAM_CUE v[10].w
#define LENS v[11].x

const vec3 LIGHT = vec3(0.45, 0.8, 0.35);
const vec3 FOE = vec3(1.0, 0.32, 0.25);
const float SMALL_R = 0.42;
const float BIG = 1.0e9;

float sq(float x) { return x * x; }

// ---------- noise ----------
float hash3(vec3 p) {
  vec3 q = fract(p * 0.3183099 + vec3(0.11, 0.17, 0.23));
  q *= 17.0;
  return fract(q.x * q.y * q.z * (q.x + q.y + q.z));
}
float noise3(vec3 x) {
  vec3 i = floor(x);
  vec3 f = fract(x);
  vec3 w = f * f * (3.0 - 2.0 * f);
  float a = hash3(i);
  float b = hash3(i + vec3(1.0, 0.0, 0.0));
  float c = hash3(i + vec3(0.0, 1.0, 0.0));
  float d = hash3(i + vec3(1.0, 1.0, 0.0));
  float e = hash3(i + vec3(0.0, 0.0, 1.0));
  float g = hash3(i + vec3(1.0, 0.0, 1.0));
  float h = hash3(i + vec3(0.0, 1.0, 1.0));
  float k = hash3(i + vec3(1.0, 1.0, 1.0));
  return mix(mix(mix(a, b, w.x), mix(c, d, w.x), w.y), mix(mix(e, g, w.x), mix(h, k, w.x), w.y), w.z);
}
float fbm(vec3 p) {
  float amp = 0.5, sum = 0.0;
  vec3 q = p;
  for (int o = 0; o < 3; o++) {
    sum += amp * noise3(q);
    q = q * 2.03 + vec3(1.7, 9.2, 3.1);
    amp *= 0.5;
  }
  return sum / 0.875;
}

// ---------- terrain ----------
float ground(float x, float z) {
  float edge = 0.6 * sin(z * 0.35);
  return CLIFF_H * (1.0 - smoothstep(-0.25, 0.25, x - edge));
}
float bodyGround(float x) { return CLIFF_H * (1.0 - smoothstep(-1.6, 1.6, x)); }
vec3 bubbleCentre() { return vec3(COL_X, bodyGround(COL_X) + HOVER, 0.0); }
vec3 groundNormal(float x, float z) {
  float e = 0.02;
  return normalize(vec3(ground(x - e, z) - ground(x + e, z), 2.0 * e, ground(x, z - e) - ground(x, z + e)));
}
float marchGround(vec3 ro, vec3 rd) {
  if (rd.y >= -1.0e-4) return -1.0;
  float t = max(0.0, (ro.y - (CLIFF_H + 0.05)) / -rd.y);
  for (int i = 0; i < 220; i++) {
    vec3 p = ro + rd * t;
    float d = p.y - ground(p.x, p.z);
    if (d < 0.0015 + 0.0005 * t) return t;
    t += max(d * 0.3, 0.002);
    if (t > 150.0) break;
  }
  return -1.0;
}

// ---------- primitives ----------
vec2 sphere(vec3 ro, vec3 rd, vec3 c, float r) {
  vec3 oc = ro - c;
  float b = dot(oc, rd);
  float h = b * b - (dot(oc, oc) - r * r);
  if (h < 0.0) return vec2(-1.0);
  float s = sqrt(h);
  return vec2(-b - s, -b + s);
}
vec3 smallCentre(int i) {
  float fi = float(i);
  float lanes[6] = float[6](-3.2, -2.1, 1.3, 2.2, 3.1, 4.0);
  float x = lanes[i];
  float z = -9.0 + fract(NOW * (0.05 + 0.012 * fi) + fi * 0.37) * 18.0;
  if ((i & 1) == 1) z = -z;
  return vec3(x, ground(x, z) + SMALL_R, z);
}
vec3 lanceHit() {
  float x = COL_X + sin(LANCE_T * 2.6) * 1.8;
  float z = 4.2;
  return vec3(x, ground(x, z), z);
}
vec3 lanceOrigin() { return bubbleCentre() + vec3(0.0, -BUB_R * 0.8, BUB_R * 0.35); }
float raySegDist(vec3 ro, vec3 rd, vec3 a, vec3 b, float tmax) {
  vec3 ba = b - a, w = ro - a;
  float d = dot(rd, ba), baba = dot(ba, ba);
  float s = clamp((dot(w, ba) - dot(w, rd) * d) / max(baba - d * d, 1.0e-5), 0.0, 1.0);
  float t = clamp(s * d - dot(w, rd), 0.0, tmax);
  return length(w + rd * t - ba * s);
}

// ---------- mist pillar: (extinction density, emissive glow) ----------
vec2 mist(vec3 p, vec3 bc) {
  float foot = ground(p.x, p.z);
  float hy = p.y - foot;
  if (hy < -0.05 || p.y > bc.y) return vec2(0.0);
  float top = bc.y - BUB_R * 0.55;
  float span = max(top - foot, 0.2);
  float h = clamp(hy / span, 0.0, 1.0);
  float s = 1.0 - h;
  float ax = COL_X - VEL_X * LEAN * s * s;      // foot trails behind the moving body
  vec2 rel = vec2(p.x - ax, p.z);
  float r = length(rel);
  float radius = mix(BOT_R, TOP_R, pow(h, 0.7));
  float column = smoothstep(radius, radius * 0.3, r) * smoothstep(top + BUB_R * 0.45, top - 0.1, p.y);
  float spreadR = BOT_R * SPREAD;
  float sheet = exp(-max(hy, 0.0) / 0.22) * smoothstep(spreadR, spreadR * 0.15, r);
  if (column + sheet < 1.0e-3) return vec2(0.0);
  float d = 0.0;
  if (column > 1.0e-3) {
    float n1 = fbm(vec3(rel.x, p.y + NOW * FLOW, rel.y) * NSCALE);   // scrolls downward
    d += column * max(n1 * 1.6 - 0.35, 0.0);
  }
  if (sheet > 1.0e-3) {
    vec2 dir = rel / max(r, 1.0e-3);                                   // scrolls radially outward
    vec3 q2 = vec3(rel.x - dir.x * NOW * FLOW * 0.6, hy * 3.0, rel.y - dir.y * NOW * FLOW * 0.6);
    float n2 = fbm(q2 * NSCALE * 1.3 + vec3(5.2, 1.3, 7.7));
    d += sheet * max(n2 * 1.7 - 0.45, 0.0);
  }
  float age = HIT_AGE;
  float band = exp(-sq((hy - age * RIP_SPD) / 0.3)) * exp(-age) * column;
  float ring = exp(-sq((r - age * 3.0) / 0.3)) * exp(-age * 2.0) * sheet;
  d *= 1.0 + band * 1.5 + ring;
  return vec2(d * DENS, band * 2.0 + ring * 1.5);
}

// ---------- shading ----------
vec3 sky(vec3 rd) { return mix(vec3(0.05, 0.06, 0.09), vec3(0.12, 0.15, 0.22), clamp(rd.y * 0.5 + 0.5, 0.0, 1.0)); }

vec3 shadeGround(vec3 p) {
  vec3 n = groundNormal(p.x, p.z);
  float plateau = smoothstep(0.5, 1.0, p.y / max(CLIFF_H, 1.0e-3));
  vec3 base = mix(vec3(0.15, 0.18, 0.21), vec3(0.21, 0.22, 0.18), plateau) * 0.45;
  float gx = abs(fract(p.x * 0.5) - 0.5), gz = abs(fract(p.z * 0.5) - 0.5);
  base += (1.0 - smoothstep(0.0, 0.025, min(gx, gz))) * 0.03;
  base = mix(base, vec3(0.09, 0.09, 0.11), smoothstep(0.2, 0.6, 1.0 - n.y));
  vec3 col = base * (max(dot(n, normalize(LIGHT)), 0.0) * 0.85 + 0.25);
  vec3 bc = bubbleCentre();
  float k = (bc.y - p.y) * 0.5 / LIGHT.y;
  float sd = length(p.xz - vec2(bc.x - LIGHT.x * k, -LIGHT.z * k));
  if (NATURAL) {
    // A soap bubble barely shadows: a faint disc (the unit inside) with a light-focusing ring.
    col *= 1.0 - smoothstep(BUB_R * 0.9, BUB_R * 0.1, sd) * 0.35;
    col += base * 0.22 * exp(-sq((sd - BUB_R * 0.6) / (0.15 * BUB_R)));
  } else {
    col *= 1.0 - smoothstep(BUB_R * 1.3, BUB_R * 0.2, sd) * 0.5;
  }
  if (SMALL_ON) {
    for (int i = 0; i < 6; i++) {
      vec3 c = smallCentre(i);
      col *= 1.0 - smoothstep(SMALL_R * 1.2, SMALL_R * 0.3, length(p.xz - c.xz)) * 0.45;
    }
  }
  if (LANCE_ON) {
    vec3 hp = lanceHit();
    vec2 dd = p.xz - hp.xz;
    col += vec3(3.0, 1.2, 0.3) * exp(-dot(dd, dd) * 10.0);
    if (abs(p.x - COL_X) < 1.85) col += vec3(0.6, 0.18, 0.03) * exp(-sq((p.z - 4.2) / 0.08)) * 0.6;
  }
  return col;
}
// ---------- glass ----------
// Glass model A ("game"): bubble_dome.wgsl at feat/bubble-optics-and-burrow 4041b2e8, owner-tuned constants.
const float TEAM_HUE_LOCK = 0.42;
const float TEAM_MENISCUS_STRENGTH = 0.26;
const float IRIDESCENCE_STRENGTH = 1.04;
const float IRIDESCENCE_EDGE_START = 0.78;
const float SOAP_SWIRL_SPEED = 0.06;
const float INNER_BOUNCE_STRENGTH = 0.38;
const float MIST_CORONA_STRENGTH = 0.48;

vec3 dichroic(float phase, vec3 team, float lock) {
  vec3 full = 0.5 + 0.5 * cos(vec3(0.0, 2.0944, 4.1888) + phase);
  vec3 warm = clamp(team * 1.15 + vec3(0.28, 0.14, 0.05) * sin(phase), 0.0, 1.0);
  vec3 cool = clamp(team.brg * 0.45 + team * 0.75 + vec3(0.10, 0.22, 0.28) * cos(phase), 0.0, 1.0);
  return mix(full, mix(warm, cool, 0.5 + 0.5 * sin(phase)), lock);
}

vec3 sampleMedia(int which, vec2 uv) {
  if (which == 0) return MEDIA_READY ? texture(media_tex, uv).rgb : vec3(0.02);
  return FOE_READY ? texture(foe_tex, uv).rgb : vec3(0.02);
}

// Returns premultiplied rgb and coverage alpha.
vec4 gameGlass(int which, vec3 p, vec3 bc, float R, vec3 rd, vec3 team, float flash, vec3 rt, vec3 up) {
  vec3 n = normalize(p - bc);
  vec3 off = (p - bc) / R;
  vec2 disk = vec2(dot(off, rt), -dot(off, up));
  float r2 = min(dot(disk, disk), 1.0);
  float r = sqrt(r2);
  float z = sqrt(max(1.0 - r2, 0.0));
  vec2 lens_uv = vec2(0.5) + disk * mix(0.48, 0.35, z);
  vec3 video = sampleMedia(which, lens_uv) * 1.25 * (1.0 - smoothstep(0.88, 0.99, r)) * (1.0 - smoothstep(0.80, 0.99, r) * 0.40);
  vec3 l = normalize(LIGHT);
  float swirl = fbm(vec3(disk * 2.4 + vec2(NOW * SOAP_SWIRL_SPEED, -NOW * SOAP_SWIRL_SPEED * 0.7), 0.0));
  float fresnel = 0.04 + 0.96 * pow(1.0 - z, 2.7);
  float F = fresnel * smoothstep(IRIDESCENCE_EDGE_START, 0.985, r);
  float phase = (1.0 - z) * 5.4 + dot(n, l) * 2.8 - disk.y * 1.4 + swirl * 3.2;
  vec3 irid = dichroic(phase, team, TEAM_HUE_LOCK);
  vec3 rim = mix(mix(vec3(0.78, 0.86, 0.94), irid, 0.68), vec3(0.85, 0.93, 1.0), pow(max(dot(n, l), 0.0), 6.0) * 0.25) * IRIDESCENCE_STRENGTH;
  float corona_band = smoothstep(0.84, 0.92, r) * (1.0 - smoothstep(0.94, 1.0, r));
  vec3 corona = mix(team, vec3(0.85, 0.93, 1.0), 0.45) * MIST_CORONA_STRENGTH * corona_band * (0.78 + 0.22 * swirl);
  vec3 meniscus = team * TEAM_MENISCUS_STRENGTH * smoothstep(-0.15, 0.85, disk.y) * smoothstep(0.55, 0.95, r) * (1.0 - smoothstep(0.97, 1.0, r));
  float spec = pow(max(dot(n, normalize(-rd + l)), 0.0), 120.0) * 1.4;
  vec3 bounce = mix(team, irid, 0.35) * INNER_BOUNCE_STRENGTH
      * pow(max(dot(n, normalize(-rd + normalize(vec3(0.55, -0.60, 0.45)))), 0.0), 14.0) * 0.45;
  vec3 ripple = team * flash * 1.6 * smoothstep(-0.3, 0.9, disk.y);
  vec3 col = video * (1.0 - F) + rim * F + corona + meniscus + vec3(spec) + bounce + ripple;
  float alpha = clamp(mix(0.92, 1.0, F) + corona_band * MIST_CORONA_STRENGTH * 0.35, 0.0, 1.0) * (1.0 - smoothstep(0.985, 1.0, r) * 0.5);
  return vec4(col * alpha, alpha);
}

// Glass model B ("natural"): a thin soap film.
//  - The clip's flat studio backdrop is keyed out, so the unit floats in clear glass.
//  - Reflectance is thin-film interference (film thickness in nm, drained thinner at the top and
//    stirred by slow swirls) times Schlick Fresnel, so the centre stays clear and colour lives
//    near the rim; there is no painted rim band.
//  - Both surfaces reflect a simple environment (sky, key-light window, fill window, ground):
//    the far wall's inner reflection is the small second highlight real bubbles show.
vec3 env(vec3 d) {
  vec3 col = d.y >= 0.0
    ? mix(vec3(0.30, 0.35, 0.43), vec3(0.09, 0.14, 0.27), pow(d.y, 0.6))
    : mix(vec3(0.17, 0.18, 0.19), vec3(0.07, 0.08, 0.09), pow(-d.y, 0.5));
  float s = max(dot(d, normalize(LIGHT)), 0.0);
  col += vec3(1.0, 0.97, 0.9) * (pow(s, 900.0) * 30.0 + smoothstep(0.965, 0.985, s) * 2.0);
  float s2 = max(dot(d, normalize(vec3(-0.7, 0.45, -0.4))), 0.0);
  col += vec3(0.7, 0.8, 1.0) * smoothstep(0.93, 0.96, s2) * 0.6;
  return col;
}
vec3 filmRGB(float cosI, float dnm) {
  float n = 1.33;
  float cosT = sqrt(max(1.0 - (1.0 - cosI * cosI) / (n * n), 0.0));
  vec3 ph = 6.2831853 * n * dnm * cosT / vec3(650.0, 532.0, 450.0);
  vec3 s = sin(ph);
  return s * s;
}
float schlick(float c, float f0) { return f0 + (1.0 - f0) * pow(1.0 - c, 5.0); }
float filmThickness(vec3 n, float seed) {
  float sw = fbm(n * 2.2 + vec3(0.0, NOW * 0.05, seed * 7.1));
  float sw2 = fbm(n * 5.0 + vec3(NOW * 0.11, seed * 3.3, 0.0));
  float drain = mix(0.45, 1.5, smoothstep(1.0, -1.0, n.y));
  return FILM_NM * drain * max(1.0 + FILM_VAR * ((sw - 0.5) * 1.6 + (sw2 - 0.5) * 0.6), 0.05);
}
vec3 filmReflect(vec3 n, float cosI, float seed) {
  return clamp(4.0 * schlick(cosI, 0.04) * filmRGB(cosI, filmThickness(n, seed)), 0.0, 1.0);
}
vec4 naturalGlass(int which, vec3 ro, vec3 rd, vec3 bc, float R, vec2 hits, vec3 team, vec3 backdrop,
                  float seed, float flash, vec3 rt, vec3 up) {
  vec3 p = ro + rd * hits.x;
  vec3 n = normalize(p - bc);
  vec3 off = (p - bc) / R;
  vec2 disk = vec2(dot(off, rt), -dot(off, up));
  float r2 = min(dot(disk, disk), 1.0);
  float r = sqrt(r2);
  float z = sqrt(max(1.0 - r2, 0.0));
  vec2 uv = vec2(0.5) + disk * mix(0.48, mix(0.48, 0.35, z), LENS);
  vec3 m = sampleMedia(which, uv);
  float key = KEY > 0.001 ? smoothstep(KEY * 0.45, KEY, length(m - backdrop)) : 1.0;
  float ma = key * (1.0 - smoothstep(0.86, 0.97, r));
  vec3 media = max(m - backdrop * (1.0 - key), 0.0) * 1.15;          // de-spill keyed edges

  float cosF = max(dot(n, -rd), 0.0);
  vec3 front = env(reflect(rd, n)) * filmReflect(n, cosF, seed);
  vec3 pb = ro + rd * hits.y;
  vec3 nb = normalize(pb - bc);
  float cosB = max(dot(rd, nb), 0.0);
  vec3 back = env(reflect(rd, -nb)) * filmReflect(nb, cosB, seed + 0.5) * 0.85;

  vec3 teamTint = mix(vec3(1.0), team * 1.4 + 0.15, TEAM_CUE * 0.7);
  float lower = smoothstep(-0.1, 0.9, disk.y) * smoothstep(0.5, 0.97, r) * (1.0 - smoothstep(0.97, 1.0, r));
  vec3 glow = team * (TEAM_CUE * 0.22 * lower + flash * 1.6 * smoothstep(-0.3, 0.9, disk.y));
  vec3 col = media * ma + (back * (1.0 - ma) + front) * teamTint * ENV_K + glow;
  return vec4(col, ma);
}

vec4 glass(int which, vec3 ro, vec3 rd, vec3 bc, float R, vec2 hits, vec3 team, vec3 backdrop,
           float seed, float flash, vec3 rt, vec3 up) {
  if (NATURAL) return naturalGlass(which, ro, rd, bc, R, hits, team, backdrop, seed, flash, rt, up);
  return gameGlass(which, ro + rd * hits.x, bc, R, rd, team, flash, rt, up);
}

vec2 cylinder(vec3 ro, vec3 rd, float cx, float rb) {
  vec2 o = ro.xz - vec2(cx, 0.0);
  vec2 d = rd.xz;
  float a = dot(d, d);
  if (a < 1.0e-8) return vec2(0.0, BIG);
  float b = dot(o, d);
  float h = b * b - a * (dot(o, o) - rb * rb);
  if (h < 0.0) return vec2(-1.0);
  float s = sqrt(h);
  return vec2((-b - s) / a, (-b + s) / a);
}

void main() {
  vec2 uv = (gl_FragCoord.xy - 0.5 * RES) / RES.y;
  vec3 ro = v[1].xyz;
  vec3 fw = normalize(v[2].xyz - ro);
  vec3 rt = normalize(cross(fw, vec3(0.0, 1.0, 0.0)));
  vec3 up = cross(rt, fw);
  vec3 rd = normalize(fw / tan(v[1].w * 0.5) + uv.x * rt + uv.y * up);

  float tScene = BIG;
  vec3 scene = sky(rd);
  float tg = marchGround(ro, rd);
  if (tg > 0.0) { tScene = tg; scene = shadeGround(ro + rd * tg); }
  if (SMALL_ON) {
    for (int i = 0; i < 6; i++) {
      vec3 c = smallCentre(i);
      vec2 hit = sphere(ro, rd, c, SMALL_R);
      if (hit.x > 0.0 && hit.x < tScene) {
        vec4 g = glass(1, ro, rd, c, SMALL_R, hit, FOE, v[9].xyz, float(i) + 1.0, 0.0, rt, up);
        scene = g.rgb + (1.0 - g.a) * scene;
        tScene = hit.x;
      }
    }
  }

  vec3 bc = bubbleCentre();
  float foot = ground(COL_X, 0.0);
  vec2 hb = sphere(ro, rd, bc, BUB_R);
  float tb = hb.x;
  float reach = bc.y - BUB_R - foot;
  float flash = exp(-sq((HIT_AGE * RIP_SPD - reach) / 0.6)) * exp(-HIT_AGE * 0.6);
  bool bubbleDone = !(tb > 0.0 && tb < tScene);

  vec3 C = vec3(0.0);
  float T = 1.0;

  float rb = max(max(BOT_R * SPREAD, BOT_R), TOP_R) + abs(VEL_X * LEAN) + 0.3;
  vec2 span = cylinder(ro, rd, COL_X, rb);
  if (abs(rd.y) > 1.0e-6) {
    float ty1 = (-0.1 - ro.y) / rd.y;
    float ty2 = (bc.y - ro.y) / rd.y;
    span = vec2(max(span.x, min(ty1, ty2)), min(span.y, max(ty1, ty2)));
  }
  float t0 = max(span.x, 0.0);
  float t1 = min(span.y, tScene);
  if (t1 > t0) {
    const int STEPS = 72;
    float dt = (t1 - t0) / float(STEPS);
    float t = t0 + dt * hash3(vec3(gl_FragCoord.xy, NOW * 13.0));
    for (int i = 0; i < STEPS; i++) {
      if (!bubbleDone && t > tb) {
        vec4 g = glass(0, ro, rd, bc, BUB_R, hb, TINT, v[8].xyz, 0.0, flash, rt, up);
        C += T * g.rgb;
        T *= 1.0 - g.a;
        bubbleDone = true;
      }
      vec3 p = ro + rd * t;
      vec2 m = mist(p, bc);
      if (m.x > 1.0e-4 || m.y > 1.0e-3) {
        float h = clamp((p.y - ground(p.x, p.z)) / max(bc.y - foot, 0.5), 0.0, 1.0);
        vec3 lit = mix(vec3(0.5, 0.55, 0.63), vec3(0.92, 0.95, 1.0), h);
        vec3 mc = mix(lit, TINT * 1.2, 0.3);
        float a = 1.0 - exp(-m.x * dt * 3.0);
        C += T * (a * mc + m.y * dt * TINT * 1.5);
        T *= 1.0 - a;
        if (T < 0.01) break;
      }
      t += dt;
    }
  }
  if (!bubbleDone) {
    vec4 g = glass(0, ro, rd, bc, BUB_R, hb, TINT, v[8].xyz, 0.0, flash, rt, up);
    C += T * g.rgb;
    T *= 1.0 - g.a;
  }
  C += T * scene;

  if (LANCE_ON) {
    float d = raySegDist(ro, rd, lanceOrigin(), lanceHit(), tScene);
    C += vec3(2.5, 0.9, 0.25) * (exp(-d * d / 0.0025) + 0.25 * exp(-d * d / 0.03));
  }

  C = C / (1.0 + C * 0.35);
  outColor = vec4(pow(C, vec3(1.0 / 2.2)), 1.0);
}
