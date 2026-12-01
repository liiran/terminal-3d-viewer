# terminal-3d-viewer

Shows a textured 3D model slowly spinning in your terminal.

```
terminal-3d-viewer model.glb
```

![An avocado model spinning in Windows Terminal while the window is resized](docs/media/demo.gif)

*A real Windows Terminal window being resized: the picture is redrawn at
each new size, with more detail when the window is bigger.
([MP4](docs/media/demo.mp4); model: Khronos "Avocado", CC0.)*

- **Written in Rust.** The 3D drawing code (the "software rasterizer") is
  written by hand in this repository. It uses no graphics card and no
  graphics library.
- **Libraries are used for two things only:** reading files (`gltf`,
  `image`) and controlling the terminal (`crossterm`).
- **Loads** `.glb` / `.gltf` (with textures), `.obj` (with `.mtl` colours
  and textures) and `.stl`.
- **Status:** a small learning project. It is not the first program to do
  this; see [docs/prior-art.md](docs/prior-art.md) for the others and how
  this one compares.

## Quick start

You need Rust (https://rustup.rs) and a terminal that supports 24-bit
colour (Windows Terminal, iTerm2, kitty, most modern Linux terminals).

```bash
cargo build --release
./target/release/terminal-3d-viewer --demo            # built-in test cube
bash scripts/fetch-models.sh                          # download sample models
./target/release/terminal-3d-viewer models/Duck.glb
```

### Keys

| Key | What it does |
|---|---|
| `q`, `Esc`, `Ctrl-C` | quit |
| `←` `→` | turn the model |
| `↑` `↓` | tilt it towards / away from you |
| `+` (or `=`), `-` | zoom in / out |
| `space` | pause or resume the spin |

### Without a terminal

These modes draw into memory and never touch the terminal, so they work in
scripts and tests.

| Option | What it does |
|---|---|
| `--snapshot out.png --size 640x480 --angle 30` | Draw one frame to a PNG file. `--tilt` and `--zoom` work too. |
| `--ansi frame.txt --cells 200x60` | Write the exact text the terminal would be sent for one frame. `cat frame.txt` in a large enough terminal should show it (checked by replaying the file in a script, not by eye). |
| `--bench --frames 300 --cells 200x60` | Measure speed (see [Measured speed](#measured-speed)). |

`--size` is in pixels. `--cells` is in terminal columns x rows; one
character cell shows two pixels, so `--cells 200x60` is `--size 200x120`.

## What is a .glb file?

A `.glb` is one file that holds a whole 3D model: its shape, its colours and
its pictures. It is the binary form of **glTF**, the format most websites
and many games use to pass 3D models around (people call it "the JPEG of
3D").

A real example: `BoxTextured.glb`, a cube with a logo on each side, is
5,956 bytes. Inside it:

- **A 12-byte header:** the letters `glTF`, a version number (2) and the
  file length.
- **A 1,336-byte piece of JSON text** that describes what is in the file.
  In plain words it says: "There is one scene. It has a node, turned a
  quarter turn so the model stands upright, which holds a mesh. The mesh
  has 24 corner points and 36 index numbers, and uses a material whose
  colour comes from picture number 0."
- **A 4,592-byte block of binary data** that the JSON points into:
  - 24 **positions** (x, y, z for each corner of the cube; a cube has 8
    corners, but each is stored three times, once per side it belongs to,
    because each side needs its own picture placement),
  - 24 **normals** (the direction each side faces, used for lighting),
  - 24 **texture coordinates** (which point of the picture belongs at each
    corner),
  - 36 **indices** (3 per triangle: "triangle 1 uses corners 0, 1, 2", and
    so on; 12 triangles, two per side),
  - one **PNG picture** of 3,750 bytes (the logo).

The words you will meet in the code:

- **Mesh:** a surface made of triangles. Everything is triangles, because
  three points always lie flat.
- **Vertex:** one corner of a triangle, with its position, normal and
  texture coordinate.
- **Texture:** a picture wrapped around the mesh.
- **Node:** a placement (move, rotate, scale) for a mesh. A car model might
  have one wheel mesh used by four nodes.
- **Material:** how a surface is coloured. This program uses only the base
  colour and the base-colour texture.

## How a triangle becomes characters on screen

Follow one triangle of the test cube's front face, seen straight on
(`--demo --angle 0 --tilt 0`) on a terminal of 200 columns by 60 rows, which
is 200 x 120 pixels. Its three corners in the model are:

```
A = (-0.5, -0.5, 0.5)    B = (0.5, -0.5, 0.5)    C = (0.5, 0.5, 0.5)
```

1. **Place the camera.** (`src/camera.rs`) The program measures the ball
   that encloses the model (radius 0.87 for this cube) and puts the camera
   just far enough back that the ball fits: 3.0 units away here. That is why
   any model fits the screen whatever its size.
2. **Transform.** (`src/raster.rs`, step 1) Each corner is multiplied by one
   4x4 matrix that combines the spin, the camera position and perspective.
   Out comes a position plus a number `w`: how far in front of the camera
   the corner is. All three corners get `w = 2.5`.
3. **Clip.** (step 2) If part of the triangle were behind the camera or off
   screen, it would be cut off here. This must happen before the next step:
   dividing by a `w` that is zero or negative gives nonsense. Our triangle
   is fully in view, so nothing happens.
4. **Project.** (step 3) Divide by `w`. This is what makes far things small.
   Then stretch to the pixel grid:

   ```
   A -> pixel (61.9, 98.1)    B -> pixel (138.1, 98.1)    C -> pixel (138.1, 21.9)
   ```

5. **Cull.** (step 4) On screen the corners A, B, C run anticlockwise, which
   means we are looking at the front of the triangle. A triangle seen from
   behind would run clockwise and be skipped, which saves drawing the far
   side of the cube.
6. **Fill.** (step 5) Visit every pixel whose centre is inside the triangle:
   about 2,900 pixels here. For each one the program knows three weights
   saying how close the pixel is to A, B and C. A pixel exactly on the edge
   shared with the neighbouring triangle is given to exactly one of the two,
   so there are no gaps and no pixels drawn twice.
7. **Depth test.** (step 6) Alongside the picture there is a second grid,
   the **depth buffer**, holding how far away the surface drawn at each
   pixel is. A pixel is only drawn if it is nearer than what is already
   there. That is how the front of the cube hides the back, whatever order
   the triangles come in.
8. **Texture.** (step 7) The weights are used to blend the corners' texture
   coordinates, giving the point of the picture this pixel shows, and the
   colour there is looked up. The blending has to allow for perspective
   (on a floor stretching away from you, the far half takes up fewer pixels
   than the near half), which is the "divide by w, blend, multiply back"
   dance in the code. For far-away surfaces a smaller copy of the picture is
   used, so the model does not sparkle as it turns.
9. **Light.** The colour is multiplied by a brightness: a little everywhere
   ("ambient") plus more the more directly the surface faces the light.
   The front face of the cube faces 53 degrees away from the light, so it
   gets 0.22 + 0.78 x 0.6 = 0.69 of full brightness.
10. **Two pixels per character.** (`src/term.rs`) The character `▀` fills
    the top half of its cell. Its text colour is set to the upper pixel and
    its background colour to the lower pixel, so each cell shows two pixels.
    For one cell the terminal is sent, for example:

    ```
    ESC[38;2;200;200;200m   text colour       = upper pixel (light grey)
    ESC[48;2;20;20;20m      background colour = lower pixel (nearly black)
    ▀
    ```

11. **Only what changed.** The program remembers the previous frame and
    sends only the cells that differ, wrapped in a "hold the picture, then
    show it all at once" pair of codes so the screen does not flicker.

## Measured speed

| Model | Triangles | Drawn per frame | Draw only | Draw + encode changed cells | Draw + encode every cell |
|---|---:|---:|---:|---:|---:|
| BoxTextured | 12 | 6 | 5122 fps | 4145 fps | 3943 fps |
| Avocado | 682 | 288 | 4266 fps | 3442 fps | 3252 fps |
| Duck | 4,212 | 1,889 | 1504 fps | 1366 fps | 1335 fps |
| DamagedHelmet | 15,452 | 7,280 | 484 fps | 466 fps | 462 fps |
| DragonAttenuation | 134,995 | 80,593 | 60 fps | 59 fps | 58 fps |

**What was measured**

- **Size:** 200 x 60 terminal cells = 200 x 120 pixels.
- **Machine:** AMD Ryzen 5 9600X (6 cores, 12 threads), Windows 11. The
  program uses **one thread**.
- **Build:** `cargo build --release`, Rust 1.99.
- **Method:** `bash scripts/bench-table.sh 7 200x60`. Each run draws 300
  frames per column with the model turning 1.2 degrees per frame (one full
  turn); the table shows the median of 7 runs.
- **Columns:** "Draw only" is the rasterizer. The other two add building
  the terminal text, either for the cells that changed since the last frame
  or for all 12,000 cells. "Drawn per frame" is the triangles left after
  skipping those facing away or out of view.

**What was not measured**

- **The terminal itself.** Nothing is written to a screen in these numbers.
  A real terminal has to parse and draw 45 to 120 kilobytes of text per
  frame, and the time that takes is not counted. On screen the program
  limits itself to 30 frames per second. How many frames per second a
  particular terminal really shows has not been measured.
- **Other programs.** No like-for-like comparison with another viewer was
  made. `terminal3d`, a Rust viewer for `.obj` files, draws wireframes
  rather than filled, textured triangles and has no mode that runs without
  a terminal, so any number set beside these would not be a fair
  comparison.

## What is supported, and what is not

**Supported**

- `.glb` and `.gltf`: all meshes in the default scene, node placement
  (including mirrored nodes), base-colour factor, base-colour texture,
  texture wrap modes, double-sided materials, cut-out transparency
  ("MASK"), triangle strips and fans, flat normals when the file has none.
- `.obj`: positions, texture coordinates, normals, faces with any number of
  corners, and from the `.mtl` file the colour (`Kd`) and colour texture
  (`map_Kd`).
- `.stl`: binary and text. Treated as Z-up (the 3D-printing convention).
- One directional light plus ambient light, perspective-correct textures,
  depth buffer, clipping against all six sides of the view.

**Not supported**

- **Animation** of any kind (skeletons, morph targets). Animated models are
  shown in their rest pose.
- **Realistic ("PBR") lighting:** no metal or roughness, no reflections, no
  normal maps, no emissive glow, no shadows. Shiny models look matt. The
  visor of the DamagedHelmet sample, for instance, is flat grey-blue.
- **See-through materials.** Blended transparency is drawn solid; glass is
  drawn as its base colour.
- **Anti-aliasing.** Edges are stair-stepped. A gap in a model that is
  thinner than one pixel shows as a dotted line (the DamagedHelmet sample
  has several). On a very finely detailed model (the dragon sample), the
  outline where one part passes in front of another shows a dotted line of
  lighter and darker pixels: triangles seen nearly edge-on, each shaded
  differently, with nothing to smooth them.
- **Per-pixel lighting.** Brightness is worked out at triangle corners and
  blended across (Gouraud shading).
- **Vertex colours, texture transforms (`KHR_texture_transform`),
  compressed meshes (Draco, meshopt), KTX2 or WebP textures, cameras and
  lights stored in the file.**
- **Other output methods:** no sixel or kitty graphics, no 256-colour
  fallback. A terminal without 24-bit colour will show wrong colours.
- **Non-square cells.** The picture assumes a character cell is twice as
  tall as it is wide, which is typical. In a font where it is not, the
  model looks stretched.
- **Y-up STL files** lie on their back, and there is no option yet to
  change the up axis.
- **Multiple threads.** One core does all the work.

## How it is checked

- **99 automated tests** (`cargo test`), all of them behaviour tests: a
  known triangle fills exactly the expected pixels; triangles sharing an
  edge cover every pixel exactly once; the nearer of two surfaces wins in
  either drawing order; a texture comes out the right way round; texture
  coordinates are perspective-correct; a triangle passing behind the camera
  is cut cleanly; a `.glb` built inside the test loads with the expected
  positions; a known picture encodes to the exact expected escape codes; a
  pretend terminal fed only the changed cells always shows the current
  frame.
- **Pictures looked at by eye.** Snapshots of the test cube (which has an
  "F" on every face, because an F looks wrong under any flip) and of the
  six sample models from several angles, at large sizes and at terminal
  size. Also one `.gltf` with separate `.bin` and `.png` files, and one
  animated model (the Khronos "Fox"), which is drawn standing still. Three `.obj` and two `.stl` files from other sources were looked at
  too; none of those had a material file, so `.mtl` colours and textures
  are covered by an automated test only.
- **`--ansi` against `--snapshot`.** `python scripts/ansi_to_png.py
  frame.txt --compare frame.png` replays the terminal text and confirms it
  is the same picture, pixel for pixel.
- **The interactive mode in an invisible terminal.**
  `python scripts/pty_smoke_test.py target/release/terminal-3d-viewer.exe --demo`
  (Windows only) starts the viewer in a pseudo console, presses keys,
  resizes it, and checks it draws, pauses, redraws and quits cleanly.
- **Not checked:** how it looks in an actual terminal window. It was built
  and tested without one.

## Where things are

| File | What is in it |
|---|---|
| `src/math.rs` | vectors and 4x4 matrices |
| `src/texture.rs` | textures, colour conversion, smaller copies for distance |
| `src/model.rs` | the in-memory model every loader produces |
| `src/load/` | `.glb`/`.gltf`, `.obj` and `.stl` loaders |
| `src/camera.rs` | fitting the camera to the model |
| `src/raster.rs` | **the rasterizer**: clip, project, cull, fill, depth, shade |
| `src/scene.rs` | draws one frame of a model |
| `src/term.rs` | picture to half-block escape codes, changed cells only |
| `src/app.rs` | the interactive loop and keys |
| `src/bench.rs` | the speed measurement |
| `src/demo.rs` | the built-in test cube |
| `src/cli.rs`, `src/main.rs` | command-line options and the program entry |

## Test models

`scripts/fetch-models.sh` downloads six models from the
[Khronos glTF Sample Assets](https://github.com/KhronosGroup/glTF-Sample-Assets)
into `models/`. They are not part of this repository and each has its own
licence, listed at the top of that script (CC BY 4.0, CC0, the SCEA Shared
Source License, CC BY-NC 4.0 and the Stanford Graphics Library licence,
depending on the model).
