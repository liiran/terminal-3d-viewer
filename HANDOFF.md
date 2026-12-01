# Handoff notes

This file exists so the work can be picked up by someone with no memory of
the session that wrote it. It is deleted when the milestone is finished.

Last updated: after interactive mode and its smoke test (commit 2fb3a60).

## What the project is

`terminal-3d-viewer model.glb` shows a textured 3D model slowly spinning in
the terminal. The software rasterizer is hand-written; crates are used only
for file parsing (`gltf`, `image`) and, later, terminal control (`crossterm`).

## Rules that apply

- **Name:** the project, crate and command are `terminal-3d-viewer` (library
  crate `terminal_3d_viewer`). The folder is still `C:\code\personal\turntable`;
  do not rename or move it. The orchestrator renames it and creates the
  private GitHub repository later. The old working name must not appear in
  any tracked file (`git grep -i` for it must find nothing). This file is the
  one exception while it exists, because it has to name the folder.
- **No GitHub, no push.** Local commits on `main` only.
- **Commit per change**, each with a message that explains it. No
  `Co-Authored-By` line or any AI attribution.
- **Write the rasterizer yourself.** Do not copy code from other viewers.
- **Tests check behaviour only.** A test must fail if the behaviour breaks.
  No tests that just list methods, fields or constants; no duplicates.
- **Green before each commit:** `cargo test` and
  `cargo clippy --all-targets -- -D warnings`.
- **Test models are not committed.** `scripts/fetch-models.sh` downloads them
  into `models/` (ignored by git) and records each model's licence.
- **Docs in plain wording** for a student who does not know 3D graphics.
  State limits plainly. Never claim more than was measured.
- **Machine quirks (Windows 11, Git Bash):** write any file containing
  backslashes with an editor tool, not through an inline shell script (the
  shell collapses backslashes). Do not open windows on the desktop.

## Commands

```bash
# Rust here is the GNU toolchain and needs MinGW on PATH:
export PATH="$HOME/.cargo/bin:$LOCALAPPDATA/Microsoft/WinGet/Packages/BrechtSanders.WinLibs.POSIX.MSVCRT_Microsoft.Winget.Source_8wekyb3d8bbwe/mingw64/bin:$PATH"
cd /c/code/personal/turntable

cargo test                                   # 88 tests at the time of writing
cargo clippy --all-targets -- -D warnings
cargo build --release

bash scripts/fetch-models.sh                 # downloads 6 models into models/

# One frame to a PNG (out/ is ignored by git):
./target/release/terminal-3d-viewer --demo --snapshot out/cube.png --size 320x240 --angle 30 --tilt 25
./target/release/terminal-3d-viewer models/Duck.glb --snapshot out/duck.png --size 400x300 --angle 30

# Speed, in memory (first numbers seen: Duck, 200x60 cells, about 1480
# frames/s drawing only, about 1290 with changed-cell encoding):
./target/release/terminal-3d-viewer models/Duck.glb --bench --cells 200x60

# One frame's terminal output, and proof it matches the snapshot:
./target/release/terminal-3d-viewer models/Duck.glb --ansi out/duck.txt --cells 200x60 --angle 40
./target/release/terminal-3d-viewer models/Duck.glb --snapshot out/duck.png --cells 200x60 --angle 40
python scripts/ansi_to_png.py out/duck.txt --compare out/duck.png   # prints "identical"
```

**What a correct snapshot looks like**

- `--demo --angle 30 --tilt 25`: a cube on a near-black background. Every
  face shows a dark, upright, readable letter **F** (not mirrored). Top face
  green, front face white (looks light grey in shade), left face cyan. At
  `--angle 150` the visible side faces are yellow and red.
- `models/BoxTextured.glb`: a grey box with a round logo on each side: blue
  sky with a white dot (sun) above a white wavy line and green hills. Sky on
  top means the texture is the right way up.
- `models/Avocado.glb`: half an avocado standing upright, brown stone in the
  middle, dark green skin round the edge.
- `models/Duck.glb`: a yellow rubber duck with an orange beak, right way up.
- `models/DragonAttenuation.glb`: a white dragon on a grey checkered cloth
  backdrop that curves up behind it.
- No holes or stray bright pixels along triangle edges; nearer parts hide
  farther parts.

## Done (commit ids from `git log --oneline`)

| Commit | What |
|---|---|
| a81654b | Empty crate, `.gitattributes` (LF), `.gitignore` |
| 7a5c101 | `src/math.rs`: vectors, 4x4 matrices, perspective, normal matrix |
| 7cc8c1f | Rename to `terminal-3d-viewer` |
| dd0e6e4 | `src/texture.rs`: textures, sRGB to linear, wrap modes, mip levels, bilinear sampling |
| eaaae14 | `src/model.rs`: `Model`/`Mesh`/`Material`, bounds, flat normals |
| 8963fc7 | `src/raster.rs`: the rasterizer (transform, 6-plane clipping, top-left fill rule, depth buffer, perspective-correct texture coordinates, one directional light plus ambient, back-face culling, double-sided and alpha cut-out materials) |
| cf5c8d7 | `src/camera.rs`: camera fitted to the model's bounding ball; `View` (yaw, pitch, zoom) |
| 5467ade | `--snapshot out.png --size WxH [--angle deg] [--tilt deg] [--zoom f]`, `--cells CxR`, `--demo` cube (`src/demo.rs`), `src/scene.rs`, `src/cli.rs`, `src/main.rs` |
| c634bd7 | `src/load/gltf.rs`: `.glb`/`.gltf` loading (node tree, base-colour factor and texture, flat normals when missing, mirrored nodes, strips/fans) |
| ca86ed3 | `scripts/fetch-models.sh`: Box, BoxTextured, Avocado, Duck, DamagedHelmet, DragonAttenuation, with licences |
| a6d4ce6 | `docs/prior-art.md` draft |
| fa58b06 | Pinhole test on a closed ball; loader checked by eye on real models |
| 9b925c8 | `src/term.rs`: half-block encoder that sends only changed cells |
| 21b22cb | `scripts/ansi_to_png.py`: turn `--ansi` output back into a picture, or compare it with a snapshot |
| 60ccb8d | `--ansi out.txt` and `--bench --frames N` (`src/bench.rs`) |
| f1907b9 | `src/app.rs`: interactive mode with keys, resize handling, terminal restore (adds `crossterm`) |
| 2fb3a60 | `scripts/pty_smoke_test.py`: runs the interactive mode in a pseudo console and presses keys |

Snapshots looked at so far (by eye, 400x300 and 320x240): demo cube at four
angles, BoxTextured, Avocado, Duck, DamagedHelmet, DragonAttenuation. All
looked right except the open question below.

## Loader check on real models: finished

Looked at by eye: demo cube (4 angles), BoxTextured, Avocado, Duck (back
and front), DamagedHelmet (angles 0, 30, 90), DragonAttenuation (fit and
zoomed), and four of them at terminal size (200x120 pixels).

- All upright, textures the right way up, nearer parts in front.
- DamagedHelmet is correct: at `--angle 0 --tilt 0` it is upright and faces
  the camera. The large grey-blue area is its visor, which is only "dark
  glass" in other viewers because they draw reflections.
- At terminal size the textures are clean (no sparkle).
- **Known visual limit, not a bug:** where a model has a slit thinner than
  one pixel between two parts (DamagedHelmet has several), it shows as a
  dotted line of background pixels. Rendering the same view at 4x the size
  shows a continuous thin gap, so it is in the model. There is no
  anti-aliasing to smooth it.
- A test (`a_closed_surface_shows_no_pinholes_from_any_angle_or_zoom` in
  `src/scene.rs`) draws a closed ball from many angles and fails on any
  crack between triangles.

## In progress

Nothing half-done. Next item is 5b below (`.stl` and `.obj`).

## Not started, in this order

(Items 2, 3 and 4 of the first version of this list are finished: half-block
encoding in `src/term.rs`, `--ansi`, and `--bench`. See the commands above.
`python scripts/ansi_to_png.py frame.txt --compare snapshot.png` printed
"identical" for Duck, DamagedHelmet and BoxTextured at 200x60 cells.)

(Item 5, interactive mode, is finished: `src/app.rs`, commit f1907b9.
`python scripts/pty_smoke_test.py target/release/terminal-3d-viewer.exe --demo`
runs it in an invisible Windows pseudo console and printed "all checks
passed": picture drawn, space pauses, arrow and + redraw, resize redraws,
q exits with code 0 and restores the terminal. It has still NOT been looked
at in a real terminal window by a person, so font and cell-shape effects
are unverified.)

5b. **More loader formats: `.stl` and `.obj`** (only if it stays cheap; else
   say so in the README and leave them out). Hand-written parsers in
   `src/load/stl.rs` and `src/load/obj.rs`, dispatched from `src/load/mod.rs`.
   STL is usually Z-up: pick a rule and document it. OBJ has v = 0 at the
   bottom of the picture (flip v). *Done when:* tests load a small inline
   STL (binary and text) and OBJ and get the expected triangles, and a
   snapshot of a real file looks right.
6. **fps table** for the README: release build, a stated size (200x60 cells
   = 200x120 pixels), at least three models with different triangle counts,
   CPU named (this machine: AMD Ryzen 5 9600X, 6 cores / 12 threads; the
   renderer is single-threaded). Median of several runs.
   `liam-ilan/terminal3d` cannot be compared fairly: it draws wireframes
   only and has no headless mode (see `docs/prior-art.md`), so report that
   it was not measured rather than estimating.
7. **`docs/prior-art.md`**: a draft exists (see below). *Done when:* the
   claims about `taigrr/trophy` and `liam-ilan/terminal3d` have been
   re-read from their own READMEs and the "not verified" notes are resolved
   or kept honestly.
8. **README.md**: what a `.glb` is with a concrete example; how a triangle
   becomes characters on screen, step by step; usage; keys; the measured
   fps table and how it was measured; limits (no animation, no PBR
   lighting, no transparency blending, no anti-aliasing, base colour only,
   single-threaded, and so on). Short labelled bullets.
9. Final check: `git grep -i` for the old working name finds nothing; delete
   this file in a last commit.

## Surprises and defects found so far

- The first commit's *message* (a81654b) still uses the old working name.
  Tracked files do not. History was not rewritten.
- `gltf` 1.4 pulls `image` 0.25; this crate depends on the same `image`
  version directly (for writing PNGs), so nothing is compiled twice.
- DamagedHelmet has 15,452 triangles and DragonAttenuation 134,995 (the
  dragon file includes a cloth backdrop).
- Textures on a 16x16 demo texture look soft when enlarged: that is the
  bilinear filtering, not a bug.
- Materials marked as blended/transparent (glTF "BLEND") are drawn solid.
  The dragon's glass-like material (`KHR_materials_transmission`) is drawn
  as plain white.
