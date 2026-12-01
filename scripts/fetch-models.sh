#!/usr/bin/env bash
# Download the test models into models/ (which git ignores).
#
# The models are NOT part of this project and are never committed. They come
# from the Khronos glTF Sample Assets collection:
#   https://github.com/KhronosGroup/glTF-Sample-Assets
# Each has its own licence, copied here from the "Legal" section of the
# model's README in that repository (read 2026-12-01):
#
#   Box               (c) 2017 Cesium. CC BY 4.0.
#   BoxTextured       (c) 2017 Cesium. CC BY 4.0. The logo on its texture is a
#                     Cesium trademark (LicenseRef-LegalMark-Cesium).
#   Avocado           2017, Microsoft. CC0 1.0 (public domain).
#   Duck              (c) 2006 Sony. SCEA Shared Source License 1.0.
#   DamagedHelmet     (c) 2018 ctxwing, CC BY 4.0 (rebuild and conversion);
#                     (c) 2016 theblueturtle_, CC BY-NC 4.0 (earlier version).
#                     Non-commercial use only.
#   DragonAttenuation (c) 1996 Stanford University Computer Graphics
#                     Laboratory; (c) 2017 Morgan McGuire. Stanford Graphics
#                     Library licence (LicenseRef-Stanford-Graphics).
#
# Usage:  bash scripts/fetch-models.sh
set -euo pipefail

# A fixed commit, so everyone measures the same files.
COMMIT=e124e8d8d7330a5372bc2b4d00d39a4a9d7997ea
BASE="https://raw.githubusercontent.com/KhronosGroup/glTF-Sample-Assets/$COMMIT/Models"
MODELS="Box BoxTextured Avocado Duck DamagedHelmet DragonAttenuation"

cd "$(dirname "$0")/.."
mkdir -p models

for name in $MODELS; do
  out="models/$name.glb"
  if [ -s "$out" ]; then
    echo "have   $out"
    continue
  fi
  echo "fetch  $out"
  curl -fL --silent --show-error -o "$out.part" "$BASE/$name/glTF-Binary/$name.glb"
  # A .glb starts with the four letters "glTF". Anything else (an error page,
  # say) is not a model.
  if [ "$(head -c 4 "$out.part")" != "glTF" ]; then
    echo "error: $name did not download as a .glb file" >&2
    rm -f "$out.part"
    exit 1
  fi
  mv "$out.part" "$out"
done

ls -l models
