#!/bin/bash
# build.sh PACK OUT: compiles the program `judge/ops/rows` with the official compiler, for x86-64 Linux. It runs in the official
# rattle/ folder. PACK is the folder of the reference pack.

set -euo pipefail
shopt -s inherit_errexit
own=$(dirname "$(dirname "$(realpath "$0")")")/rows
pack=$1
# The names of the crates and the arguments of a step come from the official build's own functions.
source bootstrap/steps.sh

programs=compiler/backend/codegen/baseline/tests/programs:test_programs
folder=build/ops
mkdir -p $folder
for crate in $(crates $programs); do
  [[ $crate != "$programs" ]] || continue
  cp "$pack/stage5/$(name "$crate")".{interface,codegen-interface,object} $folder
done
for kind in interface codegen-interface object; do source_step "$pack/rattle" $folder $programs $kind; done

options=()
for crate in core base interpreter layout limits mir std test_programs x64_backend; do
  options+=(--interface "$folder/$crate.interface" --codegen-interface "$folder/$crate.codegen-interface")
done
step "$pack/rattle" $folder rows object "${options[@]}" --baseline "$own/src/main.rt"
link "$pack/rattle" $folder rows
mv $folder/rows "$2"
sha256sum "$2"
