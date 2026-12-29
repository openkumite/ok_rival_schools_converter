"use strict";
const $ = id => document.getElementById(id);
const el = (tag, props = {}, ...kids) => {
  const e = Object.assign(document.createElement(tag), props);
  e.append(...kids);
  return e;
};
const D = window.RIVAL;

// ---- 3D stage
const renderer = new THREE.WebGLRenderer({ canvas: $("view"), antialias: true });
renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
const scene = new THREE.Scene();
scene.background = new THREE.Color(0x3a3a48);
const camera = new THREE.PerspectiveCamera(40, 1, 0.05, 400);
const orbit = new THREE.OrbitControls(camera, renderer.domElement);
const sun = new THREE.DirectionalLight(0xffffff, 2.2);
scene.add(new THREE.AmbientLight(0xffffff, 1.6), sun);
const grid = new THREE.GridHelper(12, 24, 0x8886a0, 0x55536a);
scene.add(grid);

let model = null, wanted = 0;
const arrivals = {};
window.RIVAL_GLB = (file, data) => arrivals[file]?.(data);

function loadScript(file) {
  return new Promise((ok, fail) => {
    const s = el("script", { src: `${file}.js` });
    arrivals[file] = data => { delete arrivals[file]; s.remove(); ok(Uint8Array.from(atob(data), c => c.charCodeAt(0)).buffer); };
    s.onerror = () => { s.remove(); fail(new Error(`${file}.js is missing. Run the gallery command again.`)); };
    document.head.append(s);
  });
}

function materials(root) {
  const set = new Set();
  root.traverse(o => o.isMesh && set.add(o.material));
  return set;
}

function dress(root) {
  const filter = $("smooth").checked ? THREE.LinearFilter : THREE.NearestFilter;
  for (const m of materials(root)) {
    // the console adds or subtracts these colours; glTF can only say "blend"
    const blend = m.userData.psxBlend;
    if (blend && blend !== "opaque" && blend !== "half") {
      m.blending = THREE.CustomBlending;
      m.blendEquation = blend === "subtract" ? THREE.ReverseSubtractEquation : THREE.AddEquation;
      m.blendSrc = THREE.SrcAlphaFactor;
      m.blendDst = THREE.OneFactor;
      m.depthWrite = false;
    }
    if (m.map && m.map.magFilter !== filter) {
      m.map.magFilter = m.map.minFilter = filter;
      m.map.generateMipmaps = false;
      m.map.needsUpdate = true;
    }
  }
}

async function wear(costume) {
  const { gltf } = model, { parser } = gltf, jobs = [];
  gltf.scene.traverse(o => {
    const at = o.isMesh && parser.associations.get(o);
    const maps = at && parser.json.meshes[at.meshes].primitives[at.primitives || 0].extensions?.KHR_materials_variants?.mappings;
    const map = maps?.find(m => m.variants.includes(costume));
    if (map) jobs.push(parser.getDependency("material", map.material).then(m => { o.material = m; parser.assignFinalMaterial(o); }));
  });
  await Promise.all(jobs);
  dress(gltf.scene);
  [...$("costumes").children].forEach((b, i) => b.setAttribute("aria-pressed", i === costume));
}

function drop() {
  if (!model) return;
  scene.remove(model.gltf.scene);
  model.gltf.scene.traverse(o => o.isMesh && o.geometry.dispose());
  for (const m of materials(model.gltf.scene)) { m.map?.dispose(); m.dispose(); }
  model = null;
}

function frameView() {
  orbit.maxDistance = model.kind === "arenas" ? 40 : 60;
  const box = new THREE.Box3();
  if (model.kind !== "arenas") model.gltf.scene.traverse(o => o.isMesh && box.expandByObject(o));
  const c = box.getCenter(new THREE.Vector3()), size = box.getSize(new THREE.Vector3());
  if (model.kind === "arenas") {
    // the backdrop is a drum about the middle, right from there only
    orbit.target.set(0, 1.2, 0);
    camera.position.set(0, 1.5, 5);
  } else {
    orbit.target.copy(c);
    const d = Math.max(size.y, size.x / Math.max(camera.aspect, .5)) * 2.3;
    camera.position.set(c.x + d * .45, c.y + d * .15, c.z + d * .9);
  }
  orbit.update();
}

async function showModel(kind, item, note) {
  const ticket = ++wanted;
  $("status").textContent = `Loading ${item.name}`;
  try {
    const data = await loadScript(item.file);
    const gltf = await new Promise((ok, fail) => new THREE.GLTFLoader().parse(data, "", ok, fail));
    if (ticket !== wanted) return;
    drop();
    model = { kind, item, gltf, mixer: new THREE.AnimationMixer(gltf.scene), root: gltf.scene.getObjectByName("travel") };
    model.rest = model.root?.position.clone();
    gltf.scene.traverse(o => { if (o.isMesh) o.frustumCulled = false; });
    scene.add(gltf.scene);
    grid.visible = kind === "fighters";
    scene.background.set(kind === "arenas" ? 0 : 0x3a3a48);
    dress(gltf.scene);
    showOthers();
    $("name").textContent = item.name;
    $("info").textContent = note;
    $("file").href = item.file;
    $("costumes").replaceChildren(...(item.costumes > 1 ? [...Array(item.costumes).keys()].map(i =>
      el("button", { textContent: `Costume ${i + 1}`, onclick: () => wear(i) })) : []));
    if (item.costumes > 1) await wear(0);
    $("player").hidden = !item.clips?.length;
    if (item.clips?.length) {
      $("othersbox").hidden = !item.extras;
      $("find").value = "";
      byMove = true;
      startMove(Math.max(0, item.clips.findIndex(c => c.name === "own_001")));
      listMoves();
      pose();
    }
    gltf.scene.updateMatrixWorld(true);
    frameView();
    $("status").textContent = "";
  } catch (e) {
    if (ticket === wanted) $("status").textContent = `Could not show ${item.name}: ${e.message}`;
  }
}

// ---- moves
const TICKS = 60;
let move = null, playing = true, byMove = true;

/** The clips a move plays one after the other: [number, first tick, when: ticks after the blend to the first]. */
const partsOf = (i, m) => [[i, m?.start ?? 0, 0], ...(m?.then ?? []).map(n => [model.item.clips.findIndex(c => c.name === n.clip), n.start, Math.max(1, n.at - m.blend)])]
  .filter(([i]) => i >= 0);

/** The fighter's commands, each clip of one once: several states list the same. */
function commands(f) {
  const met = new Set(), order = ["special", "attack", "throw", "team-up", "guard cancel", "movement"];
  return f.moves.toSorted((a, b) => order.indexOf(a.kind) - order.indexOf(b.kind)).filter(m => {
    const key = `${m.kind === "guard cancel"} ${m.command} ${m.clip} ${m.stance}`;
    return (m.command || m.hit || m.throw) && !met.has(key) && met.add(key);
  });
}

function listMoves() {
  const q = $("find").value.trim().toLowerCase(), { clips, moves } = model.item;
  $("bymove").setAttribute("aria-pressed", byMove);
  $("byclip").setAttribute("aria-pressed", !byMove);
  const at = new Map(clips.map((c, i) => [c.name, i]));
  const all = byMove
    ? commands(model.item).filter(m => at.has(m.clip)).map(m => ({ i: at.get(m.clip), m, text: `${m.command || "(follows)"}  ${m.kind}${m.stance === "standing" ? "" : `, ${m.stance}`}` }))
    : clips.map((c, i) => ({ i, m: moves.find(m => m.clip === c.name), text: `${c.name}${c.label ? `  ${c.label}` : ""}` }));
  const found = all.filter(e => `${e.text} ${e.m?.clip ?? ""}`.toLowerCase().includes(q));
  $("moves").replaceChildren(...found.map(e => {
    const b = el("button", { textContent: e.text, title: `Clip ${clips[e.i].name}, ${clips[e.i].ticks} ticks` });
    b.onclick = () => { startMove(e.i, e.m, byMove); mark($("moves"), [...$("moves").children].indexOf(b)); };
    b.setAttribute("aria-current", e.i === move.i && (!byMove || e.m === move.m));
    return b;
  }));
  if (!found.length) $("moves").append(el("p", { textContent: "Nothing matches. Try a command such as 236, or a clip number." }));
}

const hitText = h => `${h.damage} damage, guard ${h.guard}, hits for ${h.ticks} tick${h.ticks === 1 ? "" : "s"}${h.hits > 1 ? `, ${h.hits} hits` : ""}`;

function describe(m) {
  const names = move.parts.map(p => p.info.name), hits = move.hits;
  const lines = [`${names.join(", then ")}, ${move.ticks} ticks.`];
  if (m?.command) lines.push(`${m.command}, ${m.kind}${m.levels ? `, uses ${m.levels} of the gauge` : ""}.`);
  if (hits.length) lines.push(`${hits.map(hitText).join("; ")}.`);
  if (m?.startup) lines.push(`The first hit is on tick ${m.startup} of the move.`);
  if (m?.throw?.damage?.length) lines.push(`Throw ${m.throw.clip ?? ""}: ${m.throw.damage.map(([t, v]) => `${v} at tick ${t}`).join(", ")}.`);
  if (m?.cancels?.length) lines.push(`Cancels into ${[...new Set(m.cancels.map(c => c.command).filter(Boolean))].join(", ") || "a follow-up"}.`);
  $("detail").textContent = lines.join(" ");
}

/** Where a clip has moved the fighter by a time. */
const travel = (clip, t) => clip.tracks.find(k => k.name === "travel.position")?.createInterpolant().evaluate(t) ?? [0, 0, 0];

/** Plays a clip, or with `whole` all clips of the move `m`. */
function startMove(i, m, whole) {
  model.mixer.stopAllAction();
  let at = 0, moved = [0, 0];
  const parts = (whole ? partsOf(i, m) : [[i, 0, 0]]).map(([i, start, when], n, all) => {
    const clip = model.gltf.animations[i], info = model.item.clips[i], first = Math.max(0, Math.min(start, info.ticks - 1));
    // (copies: evaluate gives the same array again)
    const length = Math.min(info.ticks - first, (all[n + 1]?.[2] ?? Infinity) - when);
    const b = [...travel(clip, first / TICKS)], end = [...travel(clip, (first + length) / TICKS)];
    at = when;
    const p = { info, clip, at, first, extra: model.gltf.parser.json.animations[i].extras, moved: [moved[0] - (n ? b[0] : 0), moved[1] - (n ? b[2] : 0)] };
    // the next one goes on where this one ends
    moved = [p.moved[0] + end[0], p.moved[1] + end[2]];
    at += length;
    return p;
  });
  if (whole && (m?.end ?? m?.lands)) at = (m.end ?? m.lands) - m.blend;
  // some keep the last pose while they fly or slide: long enough to see it hit
  if (whole && m?.hit?.ticks && m.hit.from < 100) at = Math.max(at, m.hit.from - parts[0].first + Math.min(m.hit.ticks, 20));
  m ??= model.item.moves.find(m => m.clip === parts[0].info.name);
  move = { i, m, t: 0, wait: 0, parts, part: null, ticks: Math.max(1, at), loops: parts.length === 1 && parts[0].info.loops, hits: (whole && m?.hit) ? [m.hit] : parts[0].extra.hits ?? [] };
  $("time").max = move.ticks - 1;
  setPlaying(true);
  describe(m);
  hear(-1, 0);
}

function setPlaying(on) {
  playing = on;
  $("play").textContent = on ? "Pause" : "Play";
}

function hear(from, to) {
  if (!$("voice").checked) return;
  for (const p of move.parts) for (const [own, id] of p.extra.sounds) {
    const tick = own - p.first + p.at;
    if (own < p.first) continue;
    // from 32 on: the fighter's own; below: common
    const bank = D.sounds.find(b => b.bank === (id < 32 ? "common" : model.item.voice)), file = bank?.ids[id % 32];
    if (tick > from && tick <= to && file) play(file);
  }
}

function play(src) {
  const a = new Audio(src);
  a.play().catch(e => e.name === "NotAllowedError" || ($("status").textContent = `Could not play ${src}`));
  return a;
}

const tint = new THREE.MeshBasicMaterial({ color: 0xff3b2f, wireframe: true, depthTest: false, transparent: true, opacity: .8 });
const drum = new THREE.CylinderGeometry(1, 1, 1, 14, 1);
const marks = new THREE.Group();
scene.add(marks);

/** The cylinders the clip hits with now. */
function showAreas(tick) {
  marks.clear();
  if (!$("areas").checked) return;
  // the hit's clock starts with the clip's own first tick
  const own = tick + move.parts[0].first;
  for (const h of move.hits) {
    if (own < h.from || own >= h.from + h.ticks) continue;
    for (const a of h.areas) {
      const bone = model.gltf.scene.getObjectByName(`bone_${String(a.bone).padStart(2, "0")}`);
      if (!bone) continue;
      const m = new THREE.Mesh(drum, tint);
      bone.getWorldPosition(m.position);
      m.position.y += (a.up - a.down) / 2000;
      m.scale.set(a.radius / 1000, (a.up + a.down) / 1000, a.radius / 1000);
      m.renderOrder = 9;
      marks.add(m);
    }
  }
}

/** Shows the models the game puts in place of a bone's own at times. */
function showOthers() {
  const on = $("others").checked, { parser, scene: root } = model.gltf;
  root.traverse(o => {
    const bone = o.userData.replaces;
    if (!bone) return;
    o.scale.setScalar(on ? 1 : 0);
    // a layer the camera does not see: hiding the bone would hide what hangs on it
    const own = parser.json.nodes.find(n => n.name === bone).mesh;
    root.traverse(m => { if (m.isMesh && parser.associations.get(m)?.meshes === own) m.layers.set(on ? 1 : 0); });
  });
}

function pose() {
  const p = move.parts.findLast(p => move.t * TICKS + 1e-6 >= p.at) ?? move.parts[0];
  if (p !== move.part) {
    model.mixer.stopAllAction();
    move.part = p;
    move.action = model.mixer.clipAction(p.clip).play();
  }
  // a hair before the end, or the mixer wraps to the first frame
  move.action.time = Math.min(move.t + (p.first - p.at) / TICKS, Math.max(0, p.clip.duration - 1e-4));
  model.mixer.update(0);
  const { x, z } = model.root.position, at = model.gltf.scene.position;
  if ($("travel").checked) at.set(p.moved[0], 0, p.moved[1]);
  else at.set(model.rest.x - x, 0, model.rest.z - z);
  // the camera goes along; the grid shows the way
  const now = new THREE.Vector3(at.x + x, 0, at.z + z), way = now.clone().sub(model.seen ?? now);
  camera.position.add(way);
  orbit.target.add(way);
  model.seen = now;
  const f = Math.min(move.ticks - 1, Math.floor(move.t * TICKS + 1e-3));
  $("time").value = f;
  $("frame").textContent = `${f + 1} / ${move.ticks}`;
  model.gltf.scene.updateMatrixWorld(true);
  showAreas(f);
}

function advance(dt) {
  const end = (move.ticks - 1) / TICKS, before = move.t * TICKS;
  move.t += dt * $("speed").value;
  hear(before, Math.min(move.t, end) * TICKS);
  if (move.t < end) return;
  if (!$("repeat").checked) { move.t = end; setPlaying(false); }
  else if (move.loops && end > 0) move.t = (move.t - end) % end;
  else if ((move.wait += dt) > .4) { move.t = move.wait = 0; hear(-1, 0); }
  else move.t = end;
}

$("play").onclick = () => {
  if (!playing && move.t >= (move.ticks - 1) / TICKS) { move.t = 0; hear(-1, 0); }
  setPlaying(!playing);
};
$("time").oninput = () => { setPlaying(false); move.t = $("time").value / TICKS; };
$("find").oninput = listMoves;
$("bymove").onclick = () => { byMove = true; listMoves(); };
$("byclip").onclick = () => { byMove = false; listMoves(); };
$("others").onchange = () => model && showOthers();
$("reset").onclick = () => model && frameView();
$("smooth").onchange = () => { if (model) dress(model.gltf.scene); $("page").classList.toggle("sharp", !$("smooth").checked); };

let last = 0;
renderer.setAnimationLoop(now => {
  const dt = Math.min(.1, (now - last) / 1000);
  last = now;
  if ($("model").hidden) return;
  const { clientWidth: w, clientHeight: h } = $("tv"), size = renderer.getSize(new THREE.Vector2());
  if (w && h && (size.x !== w || size.y !== h)) {
    renderer.setSize(w, h, false);
    camera.aspect = w / h;
    camera.updateProjectionMatrix();
  }
  if (model && move && model.item.clips?.length) {
    if (playing) advance(dt);
    pose();
  }
  orbit.update();
  sun.position.copy(camera.position).sub(orbit.target).add(new THREE.Vector3(0, 2, 0));
  renderer.render(scene, camera);
});

// ---- pages
let sounding = null;
const seconds = t => `${t.toFixed(1)} s`;

function picture(i) {
  return el("figure", {}, el("a", { href: i.file, target: "_blank" }, el("img", { src: i.file, alt: i.name, loading: "lazy" })),
    el("figcaption", { textContent: i.name }, el("small", { textContent: i.note })));
}
const sheet = i => ({ ...i, note: `${i.size.join(" × ")}${i.palettes > 1 ? `, shown in ${i.palettes} palettes` : ""}` });
const pictures = l => el("div", { id: "images" }, ...l.map(picture));

/** Buttons that play a sound each. */
function pads(items) {
  return el("div", { id: "pads" }, ...items.map(s => {
    const b = el("button", {}, s.name, el("small", { textContent: seconds(s.seconds) }));
    b.onclick = () => {
      const same = sounding?.b === b;
      hush();
      if (same) return;
      sounding = { b, a: play(s.file) };
      b.setAttribute("aria-pressed", true);
      sounding.a.onended = hush;
    };
    return b;
  }));
}
const padsNote = () => el("p", { textContent: "Press a sound to play it. Press it again to stop." });

const track = m => el("div", { className: "track" }, m.name, el("audio", { src: m.file, controls: true, preload: "none", ariaLabel: m.name }));

function table(f) {
  const row = m => [m.command || "(follows)", m.kind, m.stance ?? "", [m.clip, ...(m.then ?? []).map(t => t.clip)].join(", "),
    m.hit ? m.hit.damage : m.throw?.damage?.map(d => d[1]).join(" + ") ?? "", m.hit?.guard ?? "", m.startup ?? "", m.hit ? m.hit.ticks : "",
    [...new Set((m.cancels || []).map(c => c.command).filter(Boolean))].join(", ")];
  return el("table", {},
    el("thead", {}, el("tr", {}, ...["Command", "Kind", "State", "Clips", "Damage", "Guard", "First hit tick", "Active ticks", "Cancels into"].map(t => el("th", { textContent: t, scope: "col" })))),
    el("tbody", {}, ...commands(f).map(m => el("tr", {}, ...row(m).map(t => el("td", { textContent: t }))))));
}

const show = (title, ...kids) => $("page").replaceChildren(el("h2", { textContent: title }), ...kids);

function hush() {
  sounding?.a.pause();
  sounding?.b.setAttribute("aria-pressed", false);
  sounding = null;
}

// one track at a time
document.addEventListener("play", e => document.querySelectorAll("audio, video").forEach(m => m !== e.target && m.pause()), true);

const count = (n, w) => `${n.toLocaleString("en")} ${w}${n === 1 ? "" : "s"}`;
const groups = (l, key) => [...Map.groupBy(l, key)].map(([name, items]) => ({ name, items }));
const fighterName = stem => D.fighters.find(f => stem.startsWith(f.id))?.name;
const scenes = groups(D.story, i => i.source.replace(".BIZ", ""));

const sections = [
  { name: "Fighters", model: true, items: D.fighters, show: f => showModel("fighters", f, `${count(f.triangles, "triangle")}, ${count(f.clips.length, "clip")}, ${count(f.moves.length, "command")}`) },
  { name: "Arenas", model: true, items: D.arenas, show: a => showModel("arenas", a, count(a.triangles, "triangle")) },
  { name: "Move data", items: D.fighters, show: f => show(f.name,
    el("p", { textContent: "Directions are as on a number pad, facing right: 236 is down, down-forward, forward. A tick is 1/60 of a second." }), table(f)) },
  { name: "Effects", items: D.effects.map(e => ({ ...e, title: e.name, name: fighterName(e.name) ?? `Common, ${e.name}` })), show: e => show(e.name, pictures([sheet({ ...e, name: e.title })])) },
  { name: "Pictures", items: [
    { name: "Fighters' textures", items: D.fighters.flatMap(f => f.textures.map((file, i) => ({ file, name: f.name, note: `Costume ${i + 1}` }))) },
    { name: "Fighters' faces", items: D.fighters.flatMap(f => (f.faces || []).map((file, i) => ({ file, name: f.name, note: `Face ${i + 1}` }))) },
    { name: "Arenas", items: D.arenas.flatMap(a => [["backdrop", "Backdrop"], ["texture", "Floor"]].filter(([k]) => a[k]).map(([k, note]) => ({ file: a[k], name: a.name, note }))) },
    { name: "Interface", items: (D.interface ?? []).map(sheet) },
    ...groups(D.images.map(sheet), i => i.group),
  ], show: g => show(g.name, pictures(g.items)) },
  { name: "Music", items: [{ name: "Streamed music", items: D.music }, ...groups(D.tunes, t => t.group).map(g => ({ ...g, name: `${g.name} sequences` }))],
    show: g => show(g.name, ...g.items.map(track)) },
  { name: "Sounds", items: D.sounds, show: b => show(b.name, padsNote(), pads(b.items.map(s => ({ ...s, name: `Sound ${s.id}` })))) },
  { name: "Voices", items: groups(D.voices, v => `${v.group} ${v.at[0].toUpperCase()}`), show: g => show(g.name, padsNote(), pads(g.items.map(v => ({ ...v, name: `Line ${v.at[1]}` })))) },
  { name: "Movies", items: D.movies, show: m => show(m.name, el("video", { src: m.file.replace(".avi", ".mp4"), controls: true, preload: "metadata" })) },
  { name: "Story", items: scenes, show: s => show(s.name, pictures(s.items.map(sheet)), el("h3", { textContent: "Tunes" }),
    ...D.tunes.filter(t => t.used.some(([f]) => f === s.name.toLowerCase())).map(track)) },
];

function mark(box, i) { [...box.children].forEach((b, n) => b.setAttribute("aria-current", n === i)); }

function open(s, i = 0) {
  const sec = sections[s];
  hush();
  mark($("nav"), s);
  marks.clear();
  $("model").hidden = !sec.model;
  $("page").hidden = !!sec.model;
  if (!sec.model) { wanted++; $("page").replaceChildren(); }
  $("list").replaceChildren(...sec.items.map((it, n) => el("button", { textContent: it.name, onclick: () => pick(n) })));
  const pick = n => { hush(); mark($("list"), n); sec.show(sec.items[n]); };
  pick(i);
}
$("nav").append(...sections.map((s, i) => el("button", { textContent: s.name, onclick: () => open(i) })));
open(0);
