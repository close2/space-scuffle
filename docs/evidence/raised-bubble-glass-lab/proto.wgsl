
// Colossus mist-pillar prototype: one full-screen ray-marched pass.
// Uniform lanes (all vec4f):
//  v0: resolution.xy, time, hitAge       v1: camPos.xyz, fovY
//  v2: camTarget.xyz, cliffHeight        v3: hover, bubbleRadius, pillarTopRadius, pillarFootRadius
//  v4: flow, density, groundSpread, lean v5: colossusX, colossusVelX, noiseScale, rippleSpeed
//  v6: tint.rgb, lanceOn                 v7: lanceTime, smallUnitsOn, unused, unused
struct U { v: array<vec4f, 8> };
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var media_tex: texture_2d<f32>;
@group(0) @binding(2) var media_smp: sampler;

fn res() -> vec2f { return u.v[0].xy; }
fn now() -> f32 { return u.v[0].z; }
fn hitAge() -> f32 { return u.v[0].w; }
fn cliffH() -> f32 { return u.v[2].w; }
fn hover() -> f32 { return u.v[3].x; }
fn bubR() -> f32 { return u.v[3].y; }
fn topR() -> f32 { return u.v[3].z; }
fn botR() -> f32 { return u.v[3].w; }
fn flowSpd() -> f32 { return u.v[4].x; }
fn dens() -> f32 { return u.v[4].y; }
fn spread() -> f32 { return u.v[4].z; }
fn leanK() -> f32 { return u.v[4].w; }
fn colX() -> f32 { return u.v[5].x; }
fn velX() -> f32 { return u.v[5].y; }
fn nscale() -> f32 { return u.v[5].z; }
fn ripSpd() -> f32 { return u.v[5].w; }
fn tint() -> vec3f { return u.v[6].xyz; }
fn lanceOn() -> bool { return u.v[6].w > 0.5; }
fn lanceT() -> f32 { return u.v[7].x; }
fn smallOn() -> bool { return u.v[7].y > 0.5; }

const LIGHT: vec3f = vec3f(0.45, 0.8, 0.35);
const FOE: vec3f = vec3f(1.0, 0.32, 0.25);
const SMALL_R: f32 = 0.42;
const BIG: f32 = 1.0e9;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
  var p = array<vec2f, 3>(vec2f(-1.0, -3.0), vec2f(-1.0, 1.0), vec2f(3.0, 1.0));
  return vec4f(p[i], 0.0, 1.0);
}

// ---------- noise ----------
fn sq(x: f32) -> f32 { return x * x; }
fn hash3(p: vec3f) -> f32 {
  var q = fract(p * 0.3183099 + vec3f(0.11, 0.17, 0.23));
  q = q * 17.0;
  return fract(q.x * q.y * q.z * (q.x + q.y + q.z));
}
fn noise3(x: vec3f) -> f32 {
  let i = floor(x);
  let f = fract(x);
  let w = f * f * (3.0 - 2.0 * f);
  let a = hash3(i + vec3f(0.0, 0.0, 0.0));
  let b = hash3(i + vec3f(1.0, 0.0, 0.0));
  let c = hash3(i + vec3f(0.0, 1.0, 0.0));
  let d = hash3(i + vec3f(1.0, 1.0, 0.0));
  let e = hash3(i + vec3f(0.0, 0.0, 1.0));
  let g = hash3(i + vec3f(1.0, 0.0, 1.0));
  let h = hash3(i + vec3f(0.0, 1.0, 1.0));
  let k = hash3(i + vec3f(1.0, 1.0, 1.0));
  return mix(mix(mix(a, b, w.x), mix(c, d, w.x), w.y), mix(mix(e, g, w.x), mix(h, k, w.x), w.y), w.z);
}
fn fbm(p: vec3f) -> f32 {
  var amp = 0.5;
  var sum = 0.0;
  var q = p;
  for (var o = 0; o < 3; o++) {
    sum += amp * noise3(q);
    q = q * 2.03 + vec3f(1.7, 9.2, 3.1);
    amp *= 0.5;
  }
  return sum / 0.875;
}

// ---------- terrain ----------
// Plateau (high ground) for x < cliff edge, low ground beyond; the edge wiggles along z.
fn ground(x: f32, z: f32) -> f32 {
  let edge = 0.6 * sin(z * 0.35);
  return cliffH() * (1.0 - smoothstep(-0.25, 0.25, x - edge));
}
// The body glides over the cliff on a much wider ramp than the terrain itself (CliffWalker look).
fn bodyGround(x: f32) -> f32 {
  return cliffH() * (1.0 - smoothstep(-1.6, 1.6, x));
}
fn bubbleCentre() -> vec3f {
  return vec3f(colX(), bodyGround(colX()) + hover(), 0.0);
}
fn groundNormal(x: f32, z: f32) -> vec3f {
  let e = 0.02;
  return normalize(vec3f(ground(x - e, z) - ground(x + e, z), 2.0 * e, ground(x, z - e) - ground(x, z + e)));
}
fn marchGround(ro: vec3f, rd: vec3f) -> f32 {
  if (rd.y >= -1.0e-4) { return -1.0; }
  var t = max(0.0, (ro.y - (cliffH() + 0.05)) / -rd.y);
  for (var i = 0; i < 220; i++) {
    let p = ro + rd * t;
    let d = p.y - ground(p.x, p.z);
    if (d < 0.0015 + 0.0005 * t) { return t; }
    t += max(d * 0.3, 0.002);
    if (t > 150.0) { break; }
  }
  return -1.0;
}

// ---------- primitives ----------
fn sphere(ro: vec3f, rd: vec3f, c: vec3f, r: f32) -> vec2f {
  let oc = ro - c;
  let b = dot(oc, rd);
  let h = b * b - (dot(oc, oc) - r * r);
  if (h < 0.0) { return vec2f(-1.0, -1.0); }
  let s = sqrt(h);
  return vec2f(-b - s, -b + s);
}
fn smallCentre(i: i32) -> vec3f {
  let fi = f32(i);
  var lanes = array<f32, 6>(-3.2, -2.1, 1.3, 2.2, 3.1, 4.0);
  let x = lanes[i];
  var z = -9.0 + fract(now() * (0.05 + 0.012 * fi) + fi * 0.37) * 18.0;
  if ((i & 1) == 1) { z = -z; }
  return vec3f(x, ground(x, z) + SMALL_R, z);
}
fn lanceHit() -> vec3f {
  let x = colX() + sin(lanceT() * 2.6) * 1.8;
  let z = 4.2;
  return vec3f(x, ground(x, z), z);
}
fn lanceOrigin() -> vec3f {
  return bubbleCentre() + vec3f(0.0, -bubR() * 0.8, bubR() * 0.35);
}
// Distance between the view ray (up to tmax) and segment a-b.
fn raySegDist(ro: vec3f, rd: vec3f, a: vec3f, b: vec3f, tmax: f32) -> f32 {
  let ba = b - a;
  let w = ro - a;
  let d = dot(rd, ba);
  let baba = dot(ba, ba);
  let s = clamp((dot(w, ba) - dot(w, rd) * d) / max(baba - d * d, 1.0e-5), 0.0, 1.0);
  let t = clamp(s * d - dot(w, rd), 0.0, tmax);
  return length(w + rd * t - ba * s);
}

// ---------- mist pillar ----------
// Returns (extinction density, emissive glow) at world point p.
fn mist(p: vec3f, bc: vec3f) -> vec2f {
  let foot = ground(p.x, p.z);
  let hy = p.y - foot;
  if (hy < -0.05 || p.y > bc.y) { return vec2f(0.0, 0.0); }
  let top = bc.y - bubR() * 0.55;
  let span = max(top - foot, 0.2);
  let h = clamp(hy / span, 0.0, 1.0);
  let s = 1.0 - h;
  let ax = colX() - velX() * leanK() * s * s;   // foot trails behind the moving body
  let rel = vec2f(p.x - ax, p.z);
  let r = length(rel);
  let radius = mix(botR(), topR(), pow(h, 0.7));
  let column = smoothstep(radius, radius * 0.3, r) * smoothstep(top + bubR() * 0.45, top - 0.1, p.y);
  let spreadR = botR() * spread();
  let sheet = exp(-max(hy, 0.0) / 0.22) * smoothstep(spreadR, spreadR * 0.15, r);
  if (column + sheet < 1.0e-3) { return vec2f(0.0, 0.0); }
  let t = now();
  var d = 0.0;
  if (column > 1.0e-3) {
    // Pattern scrolls downward: sample higher up as time passes.
    let n1 = fbm(vec3f(rel.x, p.y + t * flowSpd(), rel.y) * nscale());
    d += column * max(n1 * 1.6 - 0.35, 0.0);
  }
  if (sheet > 1.0e-3) {
    // Pattern scrolls radially outward along the ground.
    let dir = rel / max(r, 1.0e-3);
    let q2 = vec3f(rel.x - dir.x * t * flowSpd() * 0.6, hy * 3.0, rel.y - dir.y * t * flowSpd() * 0.6);
    let n2 = fbm(q2 * nscale() * 1.3 + vec3f(5.2, 1.3, 7.7));
    d += sheet * max(n2 * 1.7 - 0.45, 0.0);
  }
  let age = hitAge();
  let band = exp(-sq((hy - age * ripSpd()) / 0.3)) * exp(-age * 1.0) * column;
  let ring = exp(-sq((r - age * 3.0) / 0.3)) * exp(-age * 2.0) * sheet;
  d = d * (1.0 + band * 1.5 + ring);
  return vec2f(d * dens(), band * 2.0 + ring * 1.5);
}

// ---------- shading ----------
fn sky(rd: vec3f) -> vec3f {
  return mix(vec3f(0.05, 0.06, 0.09), vec3f(0.12, 0.15, 0.22), clamp(rd.y * 0.5 + 0.5, 0.0, 1.0));
}
fn shadeGround(p: vec3f) -> vec3f {
  let n = groundNormal(p.x, p.z);
  let plateau = smoothstep(0.5, 1.0, p.y / max(cliffH(), 1.0e-3));
  var base = mix(vec3f(0.15, 0.18, 0.21), vec3f(0.21, 0.22, 0.18), plateau);
  let gx = abs(fract(p.x * 0.5) - 0.5);
  let gz = abs(fract(p.z * 0.5) - 0.5);
  base += (1.0 - smoothstep(0.0, 0.025, min(gx, gz))) * 0.03;
  base = mix(base, vec3f(0.09, 0.09, 0.11), smoothstep(0.2, 0.6, 1.0 - n.y));
  var col = base * (max(dot(n, normalize(LIGHT)), 0.0) * 0.85 + 0.25);
  // Soft shadow of the raised body and its pillar foot.
  let bc = bubbleCentre();
  let sd = length(p.xz - vec2f(bc.x - LIGHT.x / LIGHT.y * (bc.y - p.y) * 0.5, -LIGHT.z / LIGHT.y * (bc.y - p.y) * 0.5));
  col *= 1.0 - smoothstep(bubR() * 1.3, bubR() * 0.2, sd) * 0.5;
  // Small-unit contact shadows.
  if (smallOn()) {
    for (var i = 0; i < 6; i++) {
      let c = smallCentre(i);
      col *= 1.0 - smoothstep(SMALL_R * 1.2, SMALL_R * 0.3, length(p.xz - c.xz)) * 0.45;
    }
  }
  // Thermal lance: hot spot plus a fading scorch line along the sweep.
  if (lanceOn()) {
    let hp = lanceHit();
    col += vec3f(3.0, 1.2, 0.3) * exp(-dot(p.xz - hp.xz, p.xz - hp.xz) * 10.0);
    let along = abs(p.x - colX()) < 1.85;
    if (along) { col += vec3f(0.6, 0.18, 0.03) * exp(-sq((p.z - 4.2) / 0.08)) * 0.6; }
  }
  return col;
}
fn shadeSmall(p: vec3f, c: vec3f, rd: vec3f) -> vec3f {
  let n = normalize(p - c);
  let fres = pow(1.0 - max(dot(n, -rd), 0.0), 3.0);
  let l = normalize(LIGHT);
  let spec = pow(max(dot(reflect(rd, n), l), 0.0), 60.0);
  return FOE * 0.32 * (max(dot(n, l), 0.0) * 0.7 + 0.3) + fres * vec3f(0.55, 0.65, 0.8) + spec;
}
// Glass of the big bubble, ported from bubble_dome.wgsl on feat/bubble-optics-and-burrow
// (uncommitted WIP, owner-tuned constants). Media is a real Veo clip sampled through the
// billboard lens exactly like the game: disk = hit offset projected on the camera plane.
const TEAM_HUE_LOCK: f32 = 0.42;
const TEAM_MENISCUS_STRENGTH: f32 = 0.26;
const IRIDESCENCE_STRENGTH: f32 = 1.04;
const IRIDESCENCE_EDGE_START: f32 = 0.78;
const SOAP_SWIRL_SPEED: f32 = 0.06;
const INNER_BOUNCE_STRENGTH: f32 = 0.38;
const MIST_CORONA_STRENGTH: f32 = 0.48;

fn dichroic(phase: f32, team: vec3f, lock: f32) -> vec3f {
  let full = 0.5 + 0.5 * cos(vec3f(0.0, 2.0944, 4.1888) + phase);
  let warm = clamp(team * 1.15 + vec3f(0.28, 0.14, 0.05) * sin(phase), vec3f(0.0), vec3f(1.0));
  let cool = clamp(team.brg * 0.45 + team * 0.75 + vec3f(0.10, 0.22, 0.28) * cos(phase), vec3f(0.0), vec3f(1.0));
  return mix(full, mix(warm, cool, 0.5 + 0.5 * sin(phase)), lock);
}

fn shadeBubble(p: vec3f, bc: vec3f, rd: vec3f, foot: f32, rt: vec3f, up: vec3f) -> vec4f {
  let n = normalize(p - bc);
  let off = (p - bc) / bubR();
  let disk = vec2f(dot(off, rt), -dot(off, up));   // +y points down the screen, as in the game
  let r2 = min(dot(disk, disk), 1.0);
  let r = sqrt(r2);
  let z = sqrt(max(1.0 - r2, 0.0));
  let lens_uv = vec2f(0.5) + disk * mix(0.48, 0.35, z);
  let media = textureSampleLevel(media_tex, media_smp, lens_uv, 0.0).rgb;
  let lens_mask = 1.0 - smoothstep(0.88, 0.99, r);
  let depth_tint = 1.0 - smoothstep(0.80, 0.99, r) * 0.40;
  var video = media * 1.25 * lens_mask * depth_tint;

  let team = tint();
  let l = normalize(LIGHT);
  let swirl = fbm(vec3f(disk * 2.4 + vec2f(now() * SOAP_SWIRL_SPEED, -now() * SOAP_SWIRL_SPEED * 0.7), 0.0));
  let fresnel = 0.04 + 0.96 * pow(1.0 - z, 2.7);
  let F = fresnel * smoothstep(IRIDESCENCE_EDGE_START, 0.985, r);
  let phase = (1.0 - z) * 5.4 + dot(n, l) * 2.8 - disk.y * 1.4 + swirl * 3.2;
  let irid = dichroic(phase, team, TEAM_HUE_LOCK);
  let rim = mix(mix(vec3f(0.78, 0.86, 0.94), irid, 0.68), vec3f(0.85, 0.93, 1.0),
                pow(max(dot(n, l), 0.0), 6.0) * 0.25) * IRIDESCENCE_STRENGTH;
  let corona_band = smoothstep(0.84, 0.92, r) * (1.0 - smoothstep(0.94, 1.0, r));
  let corona = mix(team, vec3f(0.85, 0.93, 1.0), 0.45) * MIST_CORONA_STRENGTH * corona_band * (0.78 + 0.22 * swirl);
  let meniscus = team * TEAM_MENISCUS_STRENGTH
      * smoothstep(-0.15, 0.85, disk.y) * smoothstep(0.55, 0.95, r) * (1.0 - smoothstep(0.97, 1.0, r));
  let h = normalize(-rd + l);
  let spec = pow(max(dot(n, h), 0.0), 120.0) * 1.4;
  let bounce = mix(team, irid, 0.35) * INNER_BOUNCE_STRENGTH
      * pow(max(dot(n, normalize(-rd + normalize(vec3f(0.55, -0.60, 0.45)))), 0.0), 14.0) * 0.45;

  // Hit ripple arriving from the pillar lights the lower meniscus.
  let age = hitAge();
  let reach = bc.y - bubR() - foot;
  let flash = exp(-sq((age * ripSpd() - reach) / 0.6)) * exp(-age * 0.6);
  let ripple = team * flash * 1.6 * smoothstep(-0.3, 0.9, disk.y);

  let col = video * (1.0 - F) + rim * F + corona + meniscus + vec3f(spec) + bounce + ripple;
  let alpha = clamp(mix(0.92, 1.0, F) + corona_band * MIST_CORONA_STRENGTH * 0.35, 0.0, 1.0)
      * (1.0 - smoothstep(0.985, 1.0, r) * 0.5);
  return vec4f(col, alpha);
}

fn cylinder(ro: vec3f, rd: vec3f, cx: f32, rb: f32) -> vec2f {
  let o = ro.xz - vec2f(cx, 0.0);
  let d = rd.xz;
  let a = dot(d, d);
  if (a < 1.0e-8) { return vec2f(0.0, BIG); }
  let b = dot(o, d);
  let h = b * b - a * (dot(o, o) - rb * rb);
  if (h < 0.0) { return vec2f(-1.0, -1.0); }
  let s = sqrt(h);
  return vec2f((-b - s) / a, (-b + s) / a);
}

@fragment
fn fs(@builtin(position) frag: vec4f) -> @location(0) vec4f {
  let uv = vec2f(frag.x - 0.5 * res().x, 0.5 * res().y - frag.y) / res().y;
  let ro = u.v[1].xyz;
  let fw = normalize(u.v[2].xyz - ro);
  let rt = normalize(cross(fw, vec3f(0.0, 1.0, 0.0)));
  let up = cross(rt, fw);
  let rd = normalize(fw / tan(u.v[1].w * 0.5) + uv.x * rt + uv.y * up);

  // Opaque scene: terrain and small units.
  var tScene = BIG;
  var scene = sky(rd);
  let tg = marchGround(ro, rd);
  if (tg > 0.0) { tScene = tg; scene = shadeGround(ro + rd * tg); }
  if (smallOn()) {
    for (var i = 0; i < 6; i++) {
      let c = smallCentre(i);
      let hit = sphere(ro, rd, c, SMALL_R);
      if (hit.x > 0.0 && hit.x < tScene) { tScene = hit.x; scene = shadeSmall(ro + rd * hit.x, c, rd); }
    }
  }

  let bc = bubbleCentre();
  let foot = ground(colX(), 0.0);
  let hb = sphere(ro, rd, bc, bubR());
  let tb = hb.x;
  var bubbleDone = !(tb > 0.0 && tb < tScene);

  var C = vec3f(0.0);
  var T = 1.0;

  // Bounding volume of the mist: vertical cylinder clipped to a y slab.
  let rb = max(max(botR() * spread(), botR()), topR()) + abs(velX() * leanK()) + 0.3;
  var span = cylinder(ro, rd, colX(), rb);
  let ymin = -0.1;
  let ymax = bc.y;
  if (abs(rd.y) > 1.0e-6) {
    let ty1 = (ymin - ro.y) / rd.y;
    let ty2 = (ymax - ro.y) / rd.y;
    span = vec2f(max(span.x, min(ty1, ty2)), min(span.y, max(ty1, ty2)));
  }
  let t0 = max(span.x, 0.0);
  let t1 = min(span.y, tScene);
  if (t1 > t0) {
    let steps = 72;
    let dt = (t1 - t0) / f32(steps);
    var t = t0 + dt * hash3(vec3f(frag.xy, now() * 13.0));
    for (var i = 0; i < steps; i++) {
      if (!bubbleDone && t > tb) {
        let g = shadeBubble(ro + rd * tb, bc, rd, foot, rt, up);
        C += T * g.a * g.rgb;
        T *= 1.0 - g.a;
        bubbleDone = true;
      }
      let p = ro + rd * t;
      let m = mist(p, bc);
      if (m.x > 1.0e-4 || m.y > 1.0e-3) {
        let h = clamp((p.y - ground(p.x, p.z)) / max(bc.y - foot, 0.5), 0.0, 1.0);
        let lit = mix(vec3f(0.5, 0.55, 0.63), vec3f(0.92, 0.95, 1.0), h);
        let mc = mix(lit, tint() * 1.2, 0.3);
        let a = 1.0 - exp(-m.x * dt * 3.0);
        C += T * (a * mc + m.y * dt * tint() * 1.5);
        T *= 1.0 - a;
        if (T < 0.01) { break; }
      }
      t += dt;
    }
  }
  if (!bubbleDone) {
    let g = shadeBubble(ro + rd * tb, bc, rd, foot, rt, up);
    C += T * g.a * g.rgb;
    T *= 1.0 - g.a;
  }
  C += T * scene;

  // Thermal lance beam (additive glow).
  if (lanceOn()) {
    let d = raySegDist(ro, rd, lanceOrigin(), lanceHit(), tScene);
    C += vec3f(2.5, 0.9, 0.25) * (exp(-d * d / 0.0025) + 0.25 * exp(-d * d / 0.03));
  }

  C = C / (1.0 + C * 0.35);
  return vec4f(pow(C, vec3f(1.0 / 2.2)), 1.0);
}
