# How it works, in detail

The README has the short version. This page is for anyone reading or
changing the code.

## Words you will meet in the code

- **Mesh:** a surface made of triangles. Everything is triangles, because
  three points always lie flat.
- **Vertex:** one corner of a triangle, with its position, normal (the
  direction the surface faces, used for lighting) and texture coordinate
  (which point of the picture belongs at that corner).
- **Texture:** a picture wrapped around the mesh.
- **Node:** a placement (move, rotate, scale) for a mesh. A car model might
  have one wheel mesh used by four nodes.
- **Material:** how a surface is coloured. This program uses only the base
  colour and the base-colour texture.

## One triangle, from the model to the screen

![The built-in test cube, as drawn by the program](demo-cube.png)

*The built-in test cube (`--demo`), saved with `--snapshot`. Each face has
an "F" on it, because an F looks wrong under any flip.*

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

## Modes that do not use the terminal

These draw into memory and never touch the terminal, so they work in
scripts and tests.

| Option | What it does |
|---|---|
| `--snapshot out.png --size 640x480 --angle 30` | Draw one frame to a PNG file. `--tilt` and `--zoom` work too. |
| `--ansi frame.txt --cells 200x60` | Write the exact text the terminal would be sent for one frame. `python scripts/ansi_to_png.py frame.txt --compare frame.png` replays it and checks it against a snapshot. |
| `--bench --frames 300 --cells 200x60` | Measure drawing speed. |

`--size` is in pixels. `--cells` is in terminal columns x rows; one
character cell shows two pixels, so `--cells 200x60` is `--size 200x120`.

## Speed per model, at one size

| Model | Triangles | Drawn per frame | Draw only | Draw + encode changed cells | Draw + encode every cell |
|---|---:|---:|---:|---:|---:|
| BoxTextured | 12 | 6 | 4528 fps | 3484 fps | 3350 fps |
| Avocado | 682 | 288 | 4866 fps | 3497 fps | 3379 fps |
| Duck | 4,212 | 1,889 | 2429 fps | 2043 fps | 1975 fps |
| DamagedHelmet | 15,452 | 7,280 | 900 fps | 843 fps | 833 fps |
| DragonAttenuation | 134,995 | 80,593 | 148 fps | 146 fps | 146 fps |

- **Size:** 200 x 60 terminal cells = 200 x 120 pixels.
- **Machine:** AMD Ryzen 5 9600X, Windows 11, one thread.
- **Build:** `cargo build --release`, Rust 1.99.
- **Method:** `bash scripts/bench-table.sh 7 200x60`. Each run draws 300
  frames per column with the model turning 1.2 degrees per frame (one full
  turn); the table shows the median of 7 runs.
- **Columns:** "Draw only" is the rasterizer. The other two add building
  the terminal text, either for the cells that changed since the last frame
  or for all 12,000 cells. "Drawn per frame" is the triangles left after
  skipping those facing away or out of view.
- **Not measured:** the terminal itself (nothing is written to a screen in
  these numbers), and any like-for-like comparison with another viewer.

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
| `scripts/record-demo.py` | records the README demo (Windows) |
