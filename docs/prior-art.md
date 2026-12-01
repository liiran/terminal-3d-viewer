# Prior art: other 3D viewers for the terminal

**Status: draft.** This is a survey made on 2026-12-01 by reading each
project's README and repository page. Nothing was installed or run. Star
counts and dates are what GitHub showed that day. "Not verified" means the
README did not say and the source was not read. No code from any of these
projects was copied.

## Short version

- Showing a **textured `.glb` in a terminal with a CPU rasterizer and
  half-block characters is not new.** `trophy` (Go), `rasterminal` (C++) and
  `termesh` (C++) already do it, and the two C++ projects do far more.
- **In Rust, none was found that does it.** The Rust viewers found either
  draw wireframes (`terminal3d`), have no textures (`rust-sloth`,
  `3d-terminal-renderer`), or need a GPU (`dcat`).
- The search was short. Smaller Rust projects may exist and have been
  missed.

## The projects

### liam-ilan/terminal3d
- https://github.com/liam-ilan/terminal3d
- Rust, about 320 stars, last pushed 2024-11-18.
- **Formats:** `.obj` only.
- **Picture:** wireframe edges or vertex points. No filled triangles, no
  colour, no textures.
- **Output:** braille characters or 2x2 block characters, one colour.
- **Speed claims:** none. It shows an `fps:` figure, but that is measured
  after sleeping to a 60 fps target, so it shows pacing, not rendering cost.
- **Headless or benchmark mode:** none.
- **Controls:** mouse drag to rotate, shift-drag to pan, scroll to zoom.

### taigrr/trophy
- https://github.com/taigrr/trophy
- Go, about 135 stars, last pushed 2026-11-28.
- **Formats:** `.obj`, `.glb`, `.stl`.
- **Picture:** textured. Embedded `.glb` textures are applied; its own
  software rasterizer with perspective-correct texture coordinates.
- **Output:** half-block characters. 24-bit colour: not verified.
- **Speed claims:** micro-benchmarks in nanoseconds per operation on a
  48-core AMD EPYC; no frames-per-second figure.
- **Controls:** mouse and keyboard; movable light.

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

## Where this project would be different

- **Rust, textured glTF, no GPU.** None of the Rust projects found does all
  three.
- **Small and explained.** The rasterizer is a few hundred lines with the
  reasons written next to the code, and the README walks through how a
  triangle becomes characters. It is meant to be read by someone learning.
- **Checkable without a terminal.** `--snapshot` writes a PNG, and the tests
  pin down the things that usually go wrong silently (which pixels a
  triangle owns, depth order, texture orientation, clipping).

## Where it would not be different, or is worse

- **The idea is not original.** `trophy` already shows textured `.glb`
  files with half-blocks, in Go.
- **Much less capable than `rasterminal` and `termesh`:** no PBR lighting,
  no normal maps, no transparency, no animation, no kitty or sixel output,
  one thread.
- **Fewer formats** than most of the projects above.
- **Speed is unproven against them.** `termesh` publishes about 3 ms for a
  95k-triangle model on 16 threads. No like-for-like measurement against
  any other project has been made here.
