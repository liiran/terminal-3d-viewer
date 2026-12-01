# Prior art: other 3D viewers for the terminal

A survey made on 2026-12-01 by reading each project's README and
repository page. Nothing was installed or run. Star counts and dates are
what GitHub showed that day. No code from any of these projects was copied.

- The READMEs of the two closest projects, `terminal3d` and `trophy`, were
  read twice, the second time specifically to check the claims below.
- The other projects were read once.
- "Not verified" means the README did not say and the source was not read.

## Short version

- Showing a **textured `.glb` in a terminal with a CPU rasterizer and
  half-block characters is not new.** `trophy` (Go), `rasterminal` (C++) and
  `termesh` (C++) already do it, and the two C++ projects do far more.
- **In Rust, one small project was found that draws textured models on the
  CPU:** `rasterm`, which loads `.obj` files and takes the texture as a
  separate command-line option. **None was found that loads glTF with its
  embedded textures.** The other Rust viewers found draw wireframes
  (`terminal3d`), have no textures (`rust-sloth`, `3d-terminal-renderer`),
  or need a GPU (`dcat`).
- The search was short. Smaller projects may exist and have been missed.

## The projects

### liam-ilan/terminal3d
- https://github.com/liam-ilan/terminal3d
- Rust, about 320 stars, last pushed 2024-11-18.
- **Formats:** `.obj` only.
- **Picture:** wireframe edges or vertex points. No filled triangles, no
  colour, no textures.
- **Output:** braille characters or 2x2 block characters, one colour.
- **Speed claims:** none in the README. The survey reported that its
  on-screen `fps:` figure is taken after sleeping to a 60 fps target, so it
  shows pacing, not rendering cost (from its source; not re-checked).
- **Headless or benchmark mode:** none. The only options are help and
  version.
- **Controls:** mouse drag to rotate, shift-drag to pan, scroll to zoom,
  `b` and `p` to switch drawing modes.
- **Why it was not benchmarked against this project:** it draws lines, not
  filled textured triangles, and it cannot run without a terminal. Timing
  it would have meant changing its code, and the two programs would still
  be doing different work.

### taigrr/trophy
- https://github.com/taigrr/trophy
- Go, about 135 stars, last pushed 2026-11-28.
- **Formats:** `.obj`, `.glb`, `.stl`.
- **Picture:** textured. Embedded `.glb` textures are applied; its own
  software rasterizer with perspective-correct texture coordinates.
- **Output:** its README does not say which characters it draws with ("Built
  with Ultraviolet for terminal rendering"). The survey found half-block
  code in its `framebuffer.go`. 24-bit colour: not verified.
- **Speed claims:** micro-benchmarks in nanoseconds per operation on a
  48-core AMD EPYC (for example "DrawMeshGouraudOpt 27,868 ns/op"); no
  frames-per-second figure.
- **Headless or benchmark mode:** none mentioned in the README, apart from
  `trophy info model.glb`, which prints model statistics.
- **Controls:** mouse drag and scroll; W/S, A/D, Q/E to turn; space toggles
  the spin; `+`/`-` zoom; a key to reposition the light; toggles for
  texture, wireframe and back-face culling.

### PavolUlicny/rasterminal
- https://github.com/PavolUlicny/rasterminal
- C++17, about 14 stars, last pushed 2026-11-30.
- **Formats:** `.obj`, `.ply`, `.stl`, glTF/`.glb` (including compressed
  variants), and many more through the Assimp library.
- **Picture:** textures, PBR materials, vertex colours, transparency;
  multithreaded CPU renderer.
- **Output:** kitty graphics, sixel, or half-blocks; 24-bit or 256 colours.
- **Speed claims:** none stated. Has a headless `--bench` mode.

### aubergine-ux/termesh
- https://github.com/aubergine-ux/termesh
- C++20, 0 stars, last pushed 2026-11-13.
- **Formats:** `.obj`, glTF, `.stl`, `.ply`.
- **Picture:** textures, normal maps, PBR maps, glTF animation; "software
  rasterizer written from scratch".
- **Output:** kitty graphics, sixel, 24-bit half-blocks, braille.
- **Speed claims:** "A 95k-triangle model renders in about 3 ms" (Flight
  Helmet, 94,722 triangles, 600x354 pixels, Ryzen 7 5800X with 8 cores /
  16 threads, renderer time only, no terminal output). Has `--bench`.

### Murat65536/dcat
- https://github.com/Murat65536/dcat
- Rust, about 67 stars, last pushed 2026-11-25.
- **Not a software renderer:** it uses the GPU (`wgpu`; needs Vulkan
  drivers) and loads files through Assimp.
- **Output:** kitty graphics, sixel, 24-bit characters, and others.

### jabberwock/rasterm
- https://github.com/jabberwock/rasterm
- Rust, 2 stars, 35 commits; date of last push not noted.
- **Formats:** `.obj` only, "with automatic triangle reduction".
- **Picture:** textured. "Perspective-correct texture mapping with bilinear
  sampling"; the texture is given with `--texture diffuse.png`. "No GPU, no
  OpenGL — pure CPU rasterization rendered to the terminal via ANSI escape
  codes."
- **Output:** "ASCII and 24-bit true color rendering modes". Half-blocks:
  not mentioned.
- **Speed claims:** none. Mentions "Parallel terminal output via rayon".
- **Also:** demo scenes and keyframe animation; more a small renderer with
  demos than a file viewer.

### ecumene/rust-sloth
- https://github.com/ecumene/rust-sloth
- Rust, about 830 stars, last pushed 2024-01-28.
- **Formats:** `.obj` "without textures"; vertex colours.
- **Picture:** its own software rasterizer. Output characters: not verified.

### Others, untextured
- https://github.com/autopawn/3d-ascii-viewer (C, about 250 stars): `.obj`
  and `.stl` as ASCII shading; "Textures are not supported."
- https://github.com/ashish0kumar/voxcii (C++, about 210 stars): `.obj` and
  `.stl` as ASCII shading with a depth buffer.
- https://github.com/ryanweideman/3d-terminal-renderer (Rust, about 60
  stars): a CPU rasterizer for scenes set up in code, 24-bit colour; not a
  file viewer, no textures stated.
- https://github.com/3Marz/term3d (TypeScript, about 20 stars): `.obj` and
  `.stl`; glTF is an unticked to-do.
- https://github.com/mlekhi/termcade (TypeScript, 1 star): described as a
  "Software 3D renderer for the terminal". Only the repository description
  was read.

## Where this project would be different

- **Rust, textured glTF, no GPU.** None of the Rust projects found does all
  three. `rasterm` comes nearest (Rust, textured, no GPU) but reads `.obj`
  with a separately supplied texture, not glTF.
- **Small and explained.** The rasterizer is a few hundred lines with the
  reasons written next to the code, and the README walks through how a
  triangle becomes characters. It is meant to be read by someone learning.
- **Checkable without a terminal.** `--snapshot` writes a PNG, `--ansi`
  writes the exact terminal text, `--bench` measures speed, and the tests
  pin down the things that usually go wrong silently (which pixels a
  triangle owns, depth order, texture orientation, clipping).
- **A stated frames-per-second figure with its conditions.** Of the
  projects above only `termesh` publishes one.

## Where it would not be different, or is worse

- **The idea is not original.** `trophy` already shows textured `.glb`
  files in the terminal, in Go, and `rasterm` already draws textured
  models with a CPU rasterizer in Rust.
- **Much less capable than `rasterminal` and `termesh`:** no PBR lighting,
  no normal maps, no transparency, no animation, no kitty or sixel output,
  one thread.
- **Fewer formats** than most of the projects above.
- **Slower than `termesh` by its own published figure.** `termesh` reports
  about 3 ms per frame for a 95k-triangle model at 600x354 pixels on a
  16-thread CPU. This project measured about 17 ms per frame (60 frames
  per second) for a 135k-triangle model at 200x120 pixels on one thread of
  a different CPU. Different model, size, machine and thread count, so
  this is not a like-for-like comparison, but the gap is large enough to
  say plainly. No other project was measured.
