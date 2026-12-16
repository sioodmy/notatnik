#!/usr/bin/env bash
# Optional offline render. The website ships the resulting WebP files.
set -euo pipefail
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
blender -b --python-exit-code 1 -P satellite.py -- "$work/sputnik.png"
magick "$work/sputnik.png" -quality 94 ../public/sputnik.webp
g++ -O3 -fopenmp moon.cpp -o "$work/moon"
"$work/moon" | magick -size 3600x950 -depth 8 rgba:- -shave 2x0 -trim +repage -quality 91 ../public/moon.webp
