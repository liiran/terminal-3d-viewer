# terminal-3d-viewer

Shows a textured 3D model slowly spinning in your terminal.

![An avocado model spinning in Windows Terminal while the window is resized](docs/media/demo.gif)

*A real Windows Terminal window being resized: the picture is redrawn at
each new size, with more detail when the window is bigger.
([MP4](docs/media/demo.mp4); model: Khronos "Avocado", CC0.)*

- **No graphics card needed.** All the 3D drawing (the "software
  rasterizer") is written by hand in Rust and runs on the processor, so it
  works anywhere a terminal does: a laptop without a GPU, a server you
  reach over SSH, a container.
- **Libraries are used for two things only:** reading files (`gltf`,
  `image`) and controlling the terminal (`crossterm`).
- **Loads** `.glb` / `.gltf` (with textures), `.obj` (with `.mtl` colours
  and textures) and `.stl`.

**What it is handy for**

- **A quick look at a model without opening a 3D program**, for example to
  check a download or an export before using it.
- **Models on a remote machine.** Over SSH there is no screen to open a 3D
  viewer on; the terminal is all you have.
- **3D printing.** `.stl` print files can be checked from the command line
  before slicing.
- **Pipelines and file managers.** `--snapshot model.png` turns any model
  into a picture with no window, for previews or build checks.

## Quick start

You need Rust (https://rustup.rs) and a terminal that supports 24-bit
colour (Windows Terminal, iTerm2, kitty, most modern Linux terminals).

```bash
cargo build --release
./target/release/terminal-3d-viewer --demo            # built-in test cube
bash scripts/fetch-models.sh                          # download sample models
./target/release/terminal-3d-viewer models/Duck.glb
```

| Key | What it does |
|---|---|
| `q`, `Esc`, `Ctrl-C` | quit |
| `←` `→` | turn the model |
| `↑` `↓` | tilt it towards / away from you |
| `+` (or `=`), `-` | zoom in / out |
| `space` | pause or resume the spin |

It can also draw without a terminal: `--snapshot out.png` saves one frame
as a picture, `--bench` measures speed. See `--help`, or
[docs/how-it-works.md](docs/how-it-works.md#modes-that-do-not-use-the-terminal).

## What is a .glb file?

A `.glb` is one file that holds a whole 3D model: its shape (a mesh of
triangles), its colours and its pictures (textures). It is the binary form
of **glTF**, the format most websites and many games use to pass 3D models
around.

## How it works

1. **Place the camera.** The program measures the model and puts the camera
   just far enough back that the whole model fits, whatever its size.
2. **Move the corners.** Every triangle corner is turned by the spin and
   put in perspective, so far things look smaller. Triangles facing away
   or out of view are dropped, and ones partly out of view are cut.
3. **Fill the triangles.** Each triangle is filled pixel by pixel. A depth
   buffer (how far away each pixel's surface is) makes the front hide the
   back.
4. **Colour each pixel.** The colour comes from the texture at that point,
   made lighter or darker by how much the surface faces the light.
5. **Turn pixels into characters.** The character `▀` fills the top half of
   a cell, so with its text colour set to one pixel and its background to
   the pixel below, each cell shows two pixels. Only the cells that changed
   since the last frame are sent.

The picture is one pixel per column and two per row, so a bigger window
gives a sharper picture. The same steps, followed for one real triangle
with the numbers, are in [docs/how-it-works.md](docs/how-it-works.md).

## Measured speed

How many frames per second the program can draw in memory, at different
terminal sizes. A bigger window means more pixels, so each frame costs
more.

| Terminal size (cells) | Picture (pixels) | Duck, 4,212 triangles | DamagedHelmet, 15,452 triangles |
|---|---|---|---|
| 80x24 | 80x48 | 4,198 fps | 1,133 fps |
| 120x40 | 120x80 | 3,238 fps | 1,058 fps |
| 200x60 | 200x120 | 2,161 fps | 815 fps |
| 300x90 | 300x180 | 1,302 fps | 648 fps |

- **Measured:** drawing the frame plus building the text for the cells
  that changed. `--bench --frames 150 --cells WxH`, release build, one
  thread, AMD Ryzen 5 9600X.
- **Not measured: what you see on screen.** These numbers do not include
  the terminal showing the text. A whole frame is about 21 KB of text at
  80x24 and 250 KB at 300x90 (later frames send only the changed cells),
  and how fast a real terminal displays that has not been measured. On
  screen the program draws at most 30 frames per second.
- **More models at one size:** see
  [docs/how-it-works.md](docs/how-it-works.md#speed-per-model-at-one-size).

## What is supported, and what is not

**Supported**

- **`.glb` and `.gltf`:** all meshes in the default scene, node placement,
  base colour and base-colour texture, double-sided materials, cut-out
  transparency.
- **`.obj`:** faces with any number of corners, and the colour and colour
  texture from the `.mtl` file.
- **`.stl`:** binary and text, drawn in light grey (STL has no colours).
  Treated as Z-up, the 3D-printing convention.
- **Drawing:** one light plus ambient light, perspective-correct textures,
  depth buffer, clipping.

It is meant for ordinary, working model files. A broken one is refused
with a short message.

**Not supported**

- **Animation.** Animated models are shown standing still.
- **Realistic ("PBR") lighting:** no metal, roughness, reflections, normal
  maps, glow or shadows. Shiny models look matt.
- **See-through materials:** glass and blended transparency are drawn
  solid.
- **Smooth edges (anti-aliasing):** edges are stair-stepped, and very thin
  gaps or very fine detail can show as dotted lines.
- **Per-pixel lighting:** brightness is worked out at triangle corners and
  blended across.
- **Vertex colours, texture transforms, compressed meshes (Draco,
  meshopt), KTX2 or WebP textures, cameras and lights stored in the file.**
- **Other output:** no sixel or kitty graphics, no 256-colour fallback. A
  terminal without 24-bit colour shows wrong colours.
- **Fonts whose cells are not about twice as tall as wide:** the model
  looks stretched.
- **Y-up STL files** lie on their back; there is no option yet to change
  the up axis.
- **More than one thread.** One core does all the work.
- **Very large models:** over 4 million triangles, or textures over 8192
  pixels a side. Parts past 65,536 materials or 1,024 pictures are drawn
  in plain colour.
- **Files named by a full path** such as `C:\...` inside a model. Its
  textures must sit beside it (such as `textures/a.png`).

## Where to get models

Check the licence of every model you download; many are free to view but
not to share or reuse.

- **[Sketchfab](https://sketchfab.com):** many downloadable models; pick
  the "glTF" or "GLB" download.
- **[Blender](https://www.blender.org):** File > Export > glTF 2.0 saves
  any model you make or open as `.glb`.
- **[Poly Pizza](https://poly.pizza):** free low-poly models with `.glb`
  downloads.
- **[Khronos glTF Sample Assets](https://github.com/KhronosGroup/glTF-Sample-Assets):**
  test models for the format. `bash scripts/fetch-models.sh` downloads six
  of them into `models/` (not part of this repository); their licences are
  listed at the top of that script.
- **`.obj` and `.stl`:** 3D-printing sites such as
  [Printables](https://www.printables.com) and
  [Thingiverse](https://www.thingiverse.com) have many `.stl` files. These
  usually have no colours, so they are drawn in plain grey.

## How it is tested

- **121 automated tests** (`cargo test`), all checking behaviour: for
  example, triangles sharing an edge cover every pixel exactly once, the
  nearer surface wins in either drawing order, textures come out the right
  way round, and a pretend terminal fed only the changed cells always shows
  the current frame.
- **Pictures looked at by eye:** snapshots of the test cube and of the
  sample models from several angles and sizes.
- **Terminal text checked against the picture:**
  `scripts/ansi_to_png.py` replays `--ansi` output and confirms it matches
  `--snapshot` pixel for pixel.
- **The interactive mode:** `scripts/pty_smoke_test.py` (Windows) runs the
  viewer in an invisible terminal, presses keys, resizes it and checks it
  draws, pauses and quits cleanly. It has also been watched in a real
  Windows Terminal window while recording the demo above; other terminals
  have not been tried.
