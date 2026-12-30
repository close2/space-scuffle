# Missing audio: the sound effects the game needs

The owner asked on 2026-12-29 to start with audio effects. This page is the one list of the sounds that are missing, for the agent
that makes the owner's media (`close2/space-scuffle-media-pipeline`). It says for each sound what it is called, how many clips it needs,
how long it is, when it plays and what one should hear. Pictures and videos are in [`missing-media.md`](missing-media.md).

**State today: the game has the trial's twelve sounds, one take each**, and is silent otherwise. It asks for every sound
of this page by the names below (the units' as `units/<slug>/select` and `units/<slug>/order`) and plays it as soon as its clips are in:
`tools/sounds/take_in.py` checks them against this page and takes them in, and `assets/catalog/sounds.ron` names them. The names of parts 1, 2 and 5 are those of `assets/catalog/`, checked by
script on 2026-12-29, but for seven that this page adds: `railgun_siege`, `brood_launch`, `interceptor_launch`, `singularity_cannon`,
`heal_beam`, `inject_larva` and `engineer_repair`.

## What to make first

| Order | Part | Clips |
|---|---|---|
| 1 | **The trial: 12 clips** (section "The trial"). Stop there and let the owner listen | 12 |
| 2 | [Part 1: the battle](#part-1-the-battle) | 105 |
| 3 | [Part 3: interface and alerts](#part-3-interface-and-alerts) | 11 + 15 |
| 4 | [Part 2: abilities and modes](#part-2-abilities-and-modes) | 56 |
| 5 | [Part 4: buildings and economy](#part-4-buildings-and-economy) | 30 |
| 6 | [Part 5: the units' own sounds](#part-5-the-units-own-sounds) | 264 |

**Most asked for without a clip** (three matches of 30 min in all, Swarm against the computer's Automaton, played by a script, 2026-12-30; most first):
`bullet_hit`, `ui_refusal`, `grenade_lob`, `units/hive_matron/select`, `units/nectar_worker/select`, `alert_unit_ready`, `needle_volley`,
`needle_hit`, `ui_order_attack`, `ui_group`. Next to them the other variants of `gauss_tracer`, `rocket_hit` and `glass_shatter`: with one clip
each they are heard up to 100, 60 and 40 times in a minute of fighting.

All together 481 clips; the trial's 12 are among them. Parts 1 and 3 (131 clips) are enough for a match that sounds complete.

### The trial

One clip each, two takes to choose from:

`gauss_tracer`, `railgun_siege`, `plasma_bolt`, `acid_spit`, `claw_rake`, `rocket_hit`, `glass_shatter`, `alert_base_attack`, `ui_click`,
and `select` of `pulse_bot`, `razor_mantis` and `crypt_stalker`.

They show the whole range: machine, alien, insect and grave, large and small, and the sound that returns most, the breaking bubble. Put
them also into one file, `trial/mix.wav`, about 20 s, as they would sound in a small fight, so that the owner hears them together.

## How the game should sound

- Every unit is a small creature or machine **inside a glass bubble**. Glass is the common thread: a unit's death is its bubble breaking.
- The four factions must be told apart with closed eyes:

| Faction | Material |
|---|---|
| `automaton_directorate` | Steel, servos, engines, gunpowder and electricity; heavy and honest |
| `cosmic_enclave` | Crystal, magnetic hum, psychic energy; the flying saucers of old films, but beautiful |
| `sylvan_swarm` | Chitin, wood, wings, acid; alive and wet |
| `nocturne_coven` | Bone, stone, chains, cold breath, bats; a gothic crypt, never comical |

- **Many at once.** Thirty units may shoot in the same second. What plays often is short, soft and without a sharp edge; only rare things
  (siege gun, storm, victory) may be large. A sound that is impressive alone is usually too long.
- **No spoken words, in any language**, anywhere. Units answer with sounds, not with sentences. No music either: it is not part of this list.
- **Nothing from StarCraft II or any other game or film**: no copied, sampled or imitated sound, and no name of one in a prompt. The unit
  names of this page are ours.

## Rules for every file

| | |
|---|---|
| Format | WAV, 48 kHz, 24 bit |
| Channels | Mono. Stereo only for `match_start`, `match_victory`, `match_defeat` and `match_draw` |
| Peak | At most -3 dBFS, never clipped. Do not raise quiet sounds to the same loudness: the tables say what is quiet |
| Beginning | The sound starts within 5 ms. No silence, no fade-in, no swelling before a shot |
| End | Fades to silence; no click, no cut-off tail |
| Room | Dry. No echo and no reverb: the game adds distance and place itself |
| Background | None: no hiss, no wind, no ambience, no second event in the clip |
| Loops | "loop" in the length column: the end runs into the beginning without a click or a pulse; an even level all through |
| Several clips | Variants of the same event, equally loud and equally long within a fifth, so that repetition does not tire. Not different ideas |

**Names.** `<file name>_<two digits>.wav`, for example `gauss_tracer_01.wav` to `gauss_tracer_04.wav`; a loop is `<file name>_loop_01.wav`.
Lower case, exactly the names of the tables: the game finds the sounds by them.

**Where.** In the media repository, on its `main`:

```text
audio/trial/            the trial and mix.wav
audio/battle/           part 1
audio/abilities/        part 2
audio/interface/        part 3
audio/world/            part 4
audio/units/<slug>/     part 5: select_01.wav, select_02.wav, order_01.wav, order_02.wav
audio/manifest.json     one entry per file
```

**`audio/manifest.json`** has one entry per file: `file`, `tool` (name and version), `prompt` (as sent; empty for a recording), `made`
(date), `source` and `licence` (for a recording: where it is from), `edits` (cut, fade, level, layers: everything done afterwards). If a sound is
layered from several, list each with its own origin.

**What may be used.** A sound generator, own recordings, a synthesizer, or recordings under CC0; nothing under a licence that asks for a name
to be shown or forbids commercial use. The terms of a generator must allow its output in a published game: name the terms in the manifest.
A bare test tone or noise is not a stand-in for a missing sound: if one cannot be made well, leave it out and say so.

**Money.** Spending in Google Flow is fine (owner, 2026-12-29). Any other tool: free credits or free tools only; if it costs something, stop and ask the
owner with the price.

**Check before handing in:** format, peak and first 5 ms of every file by script; loops played three times in a row; every clip listened to, or,
if you cannot listen, say so in the hand-in, so that somebody does. Hand in part by part, with the commit and a list of what is missing.

## Part 1: the battle

105 clips, folder `audio/battle/`. Shots and hits are shared: every unit that uses the effect uses its sound. The Coven's units shoot
with the Swarm's effects and share these too.

### Shots (43)

| File name | Clips | Length | When it plays | What to hear |
|---|---|---|---|---|
| `gauss_tracer` | 4 | 0.15–0.3 s | Aegis Pulse Bot, Thruster Hound shoot | Short, dry burst of an electric rifle. The most frequent shot of the game: light and never sharp |
| `sniper_tracer` | 2 | 0.6–1.0 s | Null-Wave Android shoots | One heavy, silenced crack with a thin electric tail |
| `cannon_tracer` | 3 | 0.4–0.7 s | Railgun Crawler (driving), Titan AA-Walker, Vector Interceptor on the ground, Planetary Bulwark, Hardened Shield Walker shoot | A hard cannon thump with a short metal ring |
| `railgun_siege` | 3 | 0.9–1.4 s | Railgun Crawler shoots in siege mode | The biggest gun on the ground: charge click, deep boom, a slow roll-off. Clearly heavier than `cannon_tracer` |
| `rocket_trail` | 3 | 0.4–0.8 s | Cloak Gunship, Sky Bastion, Titan AA-Walker, Vector Interceptor, Flak Array launch a rocket | Ignition and a short whoosh away from the listener |
| `grenade_lob` | 2 | 0.25–0.4 s | Shock Golem shoots | Hollow launcher thump |
| `flame_line` | 3 | 0.6–0.9 s | Pyre Outrider, Pyre Brawler spray fire | A burst of flame: ignition, roar, out |
| `plasma_bolt` | 4 | 0.25–0.5 s | Phase Tripod, Astral Projecting Grey, Mind-Storm Elder, Roswell Flying Saucer, Tesla Sentinel, Star Dreadnought shoot | A round, wet electric pulse; alien, not a film laser |
| `prism_beam` | 2 | loop, 2 s | Prismatic Saucer, Force-Matrix Grey, Saucer Interceptor hold a beam | Steady glassy hum with a slow shimmer |
| `lance_beam` | 2 | 0.6–0.9 s | Thermal Tripod sweeps its beam | A searing sweep from left to right in feeling, but recorded in mono |
| `acid_spit` | 3 | 0.25–0.5 s | Bombardier Rhino-Beetle, Bile-Artillery Beetle shoot | A pressed, wet spit out of a hard shell |
| `spore_bolt` | 3 | 0.25–0.5 s | Glaive Wasp, Sky Leviathan, Hive Matron against air, Spore Spire shoot | A soft puff with a fluttering tail |
| `needle_volley` | 3 | 0.2–0.4 s | Spine-Spitter Cobra, Hive Matron shoot | A quick row of three or four dry spines |
| `impaler_tentacle` | 2 | 0.4–0.6 s | Thorn Lasher strikes out | A whip of thick root through the air |
| `brood_launch` | 2 | 0.4–0.7 s | Spore Matriarch and Dread Nosferatu throw their broodlings and batlings | A wet release with small chittering voices |
| `interceptor_launch` | 2 | 0.3–0.5 s | Mothership Carrier lets an interceptor go | A short magnetic slide and a rising hum |

### Hits and areas (51)

| File name | Clips | Length | When it plays | What to hear |
|---|---|---|---|---|
| `bullet_hit` | 4 | 0.1–0.25 s | A rifle shot lands | Small, dry tick on hard glass or armour; quiet |
| `cannon_hit` | 3 | 0.3–0.6 s | A cannon shot lands | Dull impact with a little debris |
| `rocket_hit` | 3 | 0.4–0.8 s | A rocket or grenade lands | Small round explosion |
| `plasma_hit` | 3 | 0.2–0.4 s | A plasma bolt lands | An electric splash that fizzles out |
| `acid_hit` | 3 | 0.3–0.6 s | Acid or a spore lands | Splash and a short hiss |
| `needle_hit` | 3 | 0.1–0.25 s | A spine lands | Dry stick with a small crack |
| `beam_burn` | 2 | loop, 2 s | A beam stays on its target | Quiet sizzle |
| `lance_burn` | 2 | 0.4–0.7 s | The Thermal Tripod's beam hits | Ground catching fire in a line |
| `psi_slash` | 4 | 0.25–0.45 s | Psi-Blade Grey, Cloaked Abductor, Twin-Soul Avatar strike | An energy blade: a cut with a bright, short tone |
| `claw_rake` | 4 | 0.15–0.35 s | Razor Mantis, Brood Mite, Forager Ant, Armored Stag Behemoth strike | Dry chitin blades raking. Often thirty at once: short, not too bright |
| `weld_sparks` | 3 | 0.2–0.4 s | Welder Drone, Levitation Drone strike | A crackle of welding |
| `impaler_strike` | 2 | 0.3–0.5 s | The Thorn Lasher's root hits | Heavy, woody stab into the ground |
| `shell_impact` | 3 | 0.8–1.5 s | A siege shell or the Twin-Soul Avatar's pulse hits an area | Deep explosion with falling earth |
| `acid_burst` | 3 | 0.4–0.8 s | Acid-Burst Beetle bursts | A bubble under pressure bursts, then a wide wet splash |
| `spine_line` | 2 | 0.6–0.9 s | Subterranean Ambush Scorpion attacks from below | Spines break the ground one after the other, away from the attacker |
| `lance_sweep` | 2 | 0.5–0.8 s | Area of the Thermal Tripod's beam | A low rush of heat; plays together with `lance_beam` |
| `flak_burst` | 3 | 0.3–0.6 s | Anti-air rockets burst among flyers | Dry air burst with a scatter of fragments |
| `cleave_impact` | 2 | 0.4–0.7 s | Armored Stag Behemoth's wide blow | A heavy sweep that throws up clods of earth |

### Deaths (11)

| File name | Clips | Length | When it plays | What to hear |
|---|---|---|---|---|
| `glass_shatter` | 5 | 0.4–0.8 s | Any unit dies: its bubble breaks | The sound of this game. A thin glass sphere bursts: one clear pop, then light shards. Not a window, not a bottle |
| `vehicle_wreck` | 3 | 0.8–1.4 s | Railgun Crawler, Pyre Outrider, Pyre Brawler, Star Dreadnought are destroyed | Glass breaks, then an engine blows up and metal falls |
| `bio_burst` | 3 | 0.5–0.9 s | Subterranean Ambush Scorpion dies | Glass breaks, then a wet burst |

## Part 2: abilities and modes

56 clips, folder `audio/abilities/`.

| File name | Clips | Length | When it plays | What to hear |
|---|---|---|---|---|
| `stim_surge` | 2 | 0.5–0.8 s | A unit takes its stimulant | Injector hiss and a quick, tense breath of steam |
| `siege_anchor` | 2 | 1.5–2.5 s | Railgun Crawler goes into siege mode | Hydraulics, feet drive into the ground, a lock closes |
| `mode_seal_sweep` | 2 | 0.8–1.5 s | Any other unit changes its mode (Vector Interceptor lands, Sky Bastion sets up its zone) | Mechanical turn and lock, lighter than `siege_anchor` |
| `concussive_daze` | 2 | 0.3–0.5 s | A Shock Golem's hit slows a unit | A dull pressure thud |
| `charge_streak` | 2 | 0.4–0.7 s | Psi-Blade Grey charges | A rising rush, feet beating the ground |
| `lunge_surge` | 2 | 0.3–0.6 s | Spine-Spitter Cobra lunges | A snake's rush and hiss |
| `barrier_absorb` | 3 | 0.15–0.3 s | A barrier takes a hit | A dampened, glassy ring; quiet |
| `cloak_shimmer` | 2 | 0.5–0.9 s | A unit cloaks or uncloaks | The air folding in: soft, high, short |
| `burrow_dig` | 3 | 0.8–1.5 s | A unit digs itself in | Claws and loose earth, sinking away |
| `burrow_emerge` | 3 | 0.5–1.0 s | A unit comes out of the ground | Earth breaks open, clods fall |
| `burrow_trail` | 2 | loop, 2 s | A buried unit moves | Muffled scraping below ground |
| `teleport_depart` | 2 | 0.3–0.6 s | A unit teleports away | A short collapse of light |
| `teleport_arrive` | 2 | 0.3–0.6 s | A unit arrives | The same sound turned round, with a soft landing |
| `psionic_storm` | 2 | loop, 3 s | Mind-Storm Elder's storm rages | Crackling electric storm; must be heard as danger, over a battle |
| `graviton_beam` | 1 | loop, 2 s | Roswell Flying Saucer holds a unit in the air | A deep, wavering hum |
| `guardian_shield` | 1 | 0.6–1.0 s | Force-Matrix Grey opens its shield | A dome of light swelling up |
| `force_field` | 2 | 0.4–0.7 s | Force-Matrix Grey sets a force field | A crystal wall locks into place |
| `recharge_beam` | 1 | loop, 2 s | Harmonic Recharge Dome restores shields | A gentle, pulsing stream |
| `time_surge` | 1 | 0.8–1.2 s | Citadel Nexus speeds up a building | Clockwork running faster, golden and bright |
| `scanner_sweep` | 1 | 1.0–1.5 s | Orbital Relay scans a place | A sonar wave without a melody |
| `fungal_missile` | 2 | 0.4–0.7 s | Mycelium Shaman throws its fungus | A heavy, damp throw |
| `fungal_impact` | 2 | 0.7–1.2 s | The fungus grips the units | Roots and threads tightening |
| `neural_tentacle` | 1 | loop, 2 s | Mycelium Shaman controls an enemy | An uneasy, pulsing whisper without words |
| `microbial_shroud` | 1 | 0.8–1.4 s | Mycelium Shaman lays its cloud | A slow, thick puff |
| `abduct_tether` | 2 | 0.5–0.9 s | Tongue Chameleon pulls a unit in | A tongue shoots out, sticks and snaps back |
| `blinding_cloud` | 1 | 0.8–1.4 s | Tongue Chameleon spits its cloud | A long, dusty exhale |
| `bile_mortar` | 2 | 0.5–0.9 s | Bile-Artillery Beetle fires its mortar | A deep, wet mortar |
| `bile_splash` | 2 | 0.6–1.0 s | The bile lands | A heavy splash that eats into the ground |
| `singularity_cannon` | 1 | 2.0–3.0 s | Star Dreadnought fires its big cannon | Charge for about 2 s, then one overwhelming discharge |
| `heal_beam` | 1 | loop, 2 s | Repair Shuttle heals | A soft, regular medical hum |
| `engineer_repair` | 2 | loop, 2 s | Welder Drones repair or build | Welding and small tools, unhurried |
| `inject_larva` | 1 | 0.5–0.9 s | Hive Matron serves a hall | A wet injection |

## Part 3: interface and alerts

11 and 15 clips, folder `audio/interface/`. All of one family: glass and small bells, the same key, so that two at once do not clash. They must be
heard over a battle without being loud, and must not sound like a telephone.

### Interface (11)

| File name | Clips | Length | When it plays | What to hear |
|---|---|---|---|---|
| `ui_click` | 2 | 0.03–0.08 s | A button is pressed, by the mouse or by its key | Soft glass tick |
| `ui_back` | 1 | 0.05–0.12 s | A menu closes | The same, going down |
| `ui_refusal` | 1 | 0.15–0.3 s | An order is refused ("Not enough energy") | Short, dull double tap; not a punishment, it comes often |
| `ui_order_move` | 2 | 0.05–0.12 s | A move order is given | A light tap |
| `ui_order_attack` | 2 | 0.05–0.15 s | An attack order is given | The same tap with an edge |
| `ui_group` | 1 | 0.05–0.12 s | A control group is set | A small latch |
| `ui_place` | 1 | 0.15–0.3 s | A building site is chosen | A solid set-down |
| `ui_ping` | 1 | 0.4–0.7 s | A chosen point on the minimap | A drop falling into water |

### Alerts (15)

| File name | Clips | Length | When it plays | What to hear |
|---|---|---|---|---|
| `alert_unit_attack` | 1 | 0.6–1.0 s | A unit out of sight is under attack | Two notes, attentive |
| `alert_base_attack` | 1 | 0.8–1.2 s | "Your base is under attack." | Three notes, urgent; must be told from `alert_unit_attack` without looking |
| `alert_supply` | 1 | 0.4–0.8 s | Supply is used up | One low, blocked note |
| `alert_complete` | 1 | 0.5–0.9 s | "Construction complete" | Two rising notes, content |
| `alert_research` | 1 | 0.6–1.0 s | Research is complete | Three rising notes, brighter |
| `alert_unit_ready` | 1 | 0.2–0.4 s | A unit is ready | One small, clear note; comes very often |
| `alert_trouble` | 1 | 0.4–0.7 s | A building has lost power, a planned building was dropped, or a unit cannot reach its task | One questioning note, less urgent than the attack alerts |
| `alert_depleted` | 1 | 0.5–0.9 s | A mineral field or gas source has run out | A dry crumble with one falling note |
| `alert_player_back` | 1 | 0.5–0.9 s | The other player is back, or the match goes on | A friendly rise |
| `alert_player_away` | 1 | 0.5–0.9 s | The connection to the other player is interrupted, or the match is paused | The same, falling |
| `alert_countdown` | 1 | 0.1–0.2 s | Each second of the countdown before a match goes on | A clean tick |
| `match_start` | 1 | 1.5–2.5 s | A match begins | A short signature: glass, air and depth |
| `match_victory` | 1 | 3–5 s | "Victory" | Warm and wide |
| `match_defeat` | 1 | 3–5 s | "Defeat" | Dignified, not mocking |
| `match_draw` | 1 | 2–4 s | "Draw" | Even and open: the key of the other two, with neither the warmth of the one nor the fall of the other |

## Part 4: buildings and economy

30 clips, folder `audio/world/`.

| File name | Clips | Length | When it plays | What to hear |
|---|---|---|---|---|
| `build_start_automaton_directorate` | 2 | 0.6–1.2 s | A building is begun | Steel feet on the ground, a generator starts |
| `build_start_cosmic_enclave` | 2 | 0.6–1.2 s | The same | A rift opens and hums |
| `build_start_sylvan_swarm` | 2 | 0.6–1.2 s | The same | A seed splits and takes root |
| `build_start_nocturne_coven` | 2 | 0.6–1.2 s | The same | A tomb slab is pushed aside |
| `building_destroyed_automaton_directorate` | 2 | 1.5–2.5 s | A building is destroyed | A great glass dome cracks, then steel falls |
| `building_destroyed_cosmic_enclave` | 2 | 1.5–2.5 s | The same | A great glass dome cracks, then crystal and a dying hum |
| `building_destroyed_sylvan_swarm` | 2 | 1.5–2.5 s | The same | A great glass dome cracks, then wood and wet fibres tear |
| `building_destroyed_nocturne_coven` | 2 | 1.5–2.5 s | The same | A great glass dome cracks, then old masonry falls |
| `select_building_automaton_directorate` | 1 | 0.3–0.6 s | The player selects a building of their own | A relay closes, a machine hall hums for a moment. All four are answers, as those of the units: soft, short, none an alert |
| `select_building_cosmic_enclave` | 1 | 0.3–0.6 s | The same | A crystal is touched and rings low |
| `select_building_sylvan_swarm` | 1 | 0.3–0.6 s | The same | A large, slow breath through wood |
| `select_building_nocturne_coven` | 1 | 0.3–0.6 s | The same | Old stone settles, one chain link stirs |
| `building_burns` | 1 | loop, 4 s | A building is badly damaged | A calm fire |
| `egg_hatch` | 3 | 0.4–0.7 s | An egg or shroud opens | A tough skin tears, something slips out |
| `gather_minerals` | 4 | 0.15–0.3 s | A worker takes minerals | A small crystal chip. Runs all match long: very quiet, very short |
| `deliver_cargo` | 2 | 0.15–0.3 s | A worker delivers | A soft drop into a container |

## Part 5: the units' own sounds

264 clips: 66 units with four each, folder `audio/units/<slug>/`. Begin only after the owner has heard the trial.

- `select_01`, `select_02`: 0.3 to 0.8 s, when the player selects the unit. It says who it is.
- `order_01`, `order_02`: 0.2 to 0.6 s, when it gets an order. The same voice, shorter and with more drive.

Large units sound lower and slower, small ones higher and quicker. No words. Eggs, cocoons and interceptors have no voice and are left out.

**`automaton_directorate`** (15 units)

| Slug | Unit | Character of its sound |
|---|---|---|
| `welder_drone` | Welder Drone | Small servo and two friendly tones |
| `pulse_bot` | Aegis Pulse Bot | A sturdy servo and a short radio crackle |
| `railgun_crawler` | Railgun Crawler | Heavy tracks and a diesel note |
| `shock_golem` | Shock Golem | Slow, heavy steps of steel |
| `jet_jumper` | Thruster Hound | Two quick thruster puffs |
| `specter_android` | Null-Wave Android | A filtered breath, almost silent |
| `napalm_wheeler` | Pyre Outrider | An engine revving, a pilot flame |
| `colossus_mech` | Titan AA-Walker | A giant hydraulic groan |
| `vector_interceptor` | Vector Interceptor | A jet turning up |
| `repair_shuttle` | Repair Shuttle | Soft rotors, a medical beep |
| `sky_bastion` | Sky Bastion | Deep engines holding still |
| `cloak_gunship` | Cloak Gunship | Muffled rotor beat |
| `omni_probe_drone` | Omni-Probe Drone | Curious chirping electronics |
| `napalm_brawler` | Pyre Brawler | Heavy steps, flames idling |
| `star_dreadnought` | Star Dreadnought | A hull as large as a street, a low horn |

**`cosmic_enclave`** (15 units)

| Slug | Unit | Character of its sound |
|---|---|---|
| `psi_grey` | Psi-Blade Grey | A blade igniting, a proud hum |
| `flying_saucer` | Roswell Flying Saucer | A spinning saucer from an old film |
| `grav_harvester` | Levitation Drone | A round, floating "wom" |
| `warp_strider` | Phase Tripod | Three metal legs and a ticking core |
| `prism_weaver` | Force-Matrix Grey | Glass tones in a row |
| `astral_vagrant` | Astral Projecting Grey | A voice from far away, without words |
| `cerebral_elder` | Mind-Storm Elder | A deep mental hum |
| `shadow_visitor` | Cloaked Abductor | A whisper turned backwards, without words |
| `void_goliath` | Hardened Shield Walker | Heavy walker with a shield's hum |
| `tripod_annihilator` | Thermal Tripod | Towering legs, a deep fog horn |
| `stealth_eye_orb` | Stealth Eye Orb | One faint lens click |
| `phase_prism_saucer` | Phase Transporter | A prism turning |
| `prismatic_saucer` | Prismatic Saucer | Charged crystals singing |
| `mothership_carrier` | Mothership Carrier | A vast choir-like drone, no melody |
| `twin_soul_avatar` | Twin-Soul Avatar | Two voices locked in one, without words |

**`sylvan_swarm`** (18 units)

| Slug | Unit | Character of its sound |
|---|---|---|
| `rhino_beetle` | Bombardier Rhino-Beetle | A deep beetle grunt, shell plates |
| `nectar_worker` | Forager Ant | Quick ant legs, a click |
| `razor_mantis` | Razor Mantis | A sharp chitter, blades |
| `volatile_tick` | Acid-Burst Beetle | Gurgling liquid under pressure |
| `mortar_stag` | Bile-Artillery Beetle | A bubbling growl |
| `thorn_viper` | Spine-Spitter Cobra | A hiss with a rattle |
| `burrow_scorpion` | Subterranean Ambush Scorpion | Slow clicking pincers |
| `sonic_bat` | Glaive Wasp | Leathery wings, a shrill squeal |
| `sky_leviathan` | Sky Leviathan | A whale's call under water |
| `spore_matriarch` | Spore Matriarch | A slow, mourning call with tiny voices |
| `stag_behemoth` | Armored Stag Behemoth | A bull's roar out of a huge chest |
| `hive_matron` | Hive Matron | A commanding throaty call |
| `mycelium_shaman` | Mycelium Shaman | A mouldy, slow breath |
| `tongue_chameleon` | Tongue Chameleon | A wet smack and a purr |
| `amber_pollen_dome` | Amber Spore Balloon | A taut skin full of air |
| `brood_mite` | Brood Mite | A tiny screech |
| `amber_ferry_dome` | Amber Ferry Balloon | The same balloon, larger and slower |
| `grove_larva` | Grove Larva | A small, soft squirm |

**`nocturne_coven`** (18 units)

| Slug | Unit | Character of its sound |
|---|---|---|
| `ghoul_thrall` | Ghoul Thrall | A tired groan and a spade |
| `crypt_stalker` | Feral Ghoul | A hungry snarl |
| `blighted_bloater` | Blighted Bloater | A sick gurgle, close to bursting |
| `necro_mortar` | Plague Mortar | A rusty wagon and a cough |
| `bone_juggernaut` | Bone Juggernaut | Dry bones and a heavy grunt |
| `blood_spitter` | Gargoyle Fiend | A stone throat hissing |
| `grave_burrower` | Grave Wyrm | A worm grinding through gravel |
| `vampire_bat_fiend` | Vampire Bat-Fiend | Bat wings and an evil squeak |
| `dread_gargoyle` | Dread Gargoyle | Stone wings, a hollow cry |
| `dread_nosferatu` | Dread Nosferatu | A long, cold breath, small bats |
| `abomination_behemoth` | Abomination Behemoth | A stitched giant's bellow, chains |
| `vampire_matriarch` | Vampire Matriarch | A low, amused hum |
| `necro_acolyte` | Necromancer Acolyte | A murmured chant without real words |
| `spectral_lasher` | Chain Wraith | Chains and a ghostly moan |
| `soul_lantern` | Soul Lantern | A lantern creaking, a faint sigh |
| `blood_batling` | Blood Batling | A tiny flutter and squeak |
| `soul_ferry` | Soul Ferry | An old boat's timber |
| `crypt_grub` | Crypt Larva | A small, damp wriggle |

## Not wanted yet

Music, background ambience of the maps, footsteps and engines of moving units, the Coven's own shots, spoken announcements.
