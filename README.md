# rattle-mac

A compiler for [Rattle](https://github.com/anthropics/rattle) that runs natively on Apple silicon Macs and makes native macOS programs.

The official compiler runs on x86-64 Linux and writes x86-64 machine code. This project keeps its whole front end (parsing, types, ownership, contracts, proofs) as it is, and adds what a Mac needs behind it:

| Folder | What it is |
|---|---|
| `translate/` | Translates MIR, the compiler's checked intermediate form, to LLVM IR. Rust, without outside crates |
| `runtime/` | The C code in every program: start, threads, memory, and the system calls of the standard library answered with macOS functions |
| `vrc/` | The command that you use: `check`, `build`, `run`, `test`, `prove`, `clean` |
| `chain/` | Gets the official source and builds the compiler from it |
| `judge/` | Decides whether the compiler is right |

> [!WARNING]
> This is not an Anthropic product. It is young, and Rattle itself is a research preview. Don't use it for untrusted code, or where a wrong result does harm.

## What you can rely on, and what you can't

- **Proofs end at MIR.** `vrc prove` checks a program's contracts down to MIR with the official proof checker. The way from there to machine code (our translator, our runtime, Apple's clang and linker) is tested and not proved. The official x86-64 backend is proved, so this is a weaker promise. Single crates and whole programs can be proved. If a program calls C, the contracts of those C functions are trusted, and `vrc` keeps the list of them in a file that you accept. A program that C calls back, or that links anything but libSystem, gets no verdict for the whole program.
- **It compiles itself, byte for byte.** Built with this project, the official compiler (about 960,000 lines) runs on a Mac and writes the same 1,465 files as the official build on Linux, down to the executable with the published SHA-256.
- **It is compared with independent answers:** the official test programs, random programs with the answers of the official compiler on x86-64, every scalar operation at its edge cases, and random programs that rustc builds too. `judge/README.md` lists every check.
- **Known defects are in `judge/ledger/`.** An open one is that programs which make types without end at run time are refused or need too much memory.
- **Speed.** These are rough values from a busy computer. Most of the loops in `judge/kernels` take about as long as with rustc. Loops that write through `&mut` in a way that LLVM has to be told about are slower, the worst about 7 times. `judge/kernels/README.md` has the numbers and the cause.
- **Only macOS on Apple silicon (14.4 or later) is supported.** Libraries for iOS build, and nobody has run one on a device. `platform/README.md` says what other platforms still need.

## What you need

- A Mac with Apple silicon. 24 GB of memory is what we use. The largest step takes about 10 GB, once.
- Xcode with the version of clang in `pins/pins.json`. Builds use a copy of it, so a later update of Xcode changes nothing. With another version, `pins/apple.ts` stops and says which one it found.
- [rustup](https://rustup.rs). The pinned toolchains are `1.99.0` and the nightly in `pins/pins.json`.
- Node.js 24 or later, which runs the scripts without a build step.
- The [GitHub CLI](https://cli.github.com), signed in. It downloads the reference pack.

## Build it

```sh
git clone https://github.com/VegaLabsHQ/rattle-mac.git
cd rattle-mac
node pins/apple.ts      # copies clang, the linker and the SDK out of your Xcode
node chain/fetch.ts     # the official source, checked file by file
node chain/pack.ts      # the reference pack: what the official build gives on Linux
node chain/patched.ts   # builds the compiler into build/toolchain/
```

The last command takes about 4 minutes. The first time it also builds the proof checker, which takes 10 to 20 more. What is downloaded and built is kept in `~/.cache/vega/` and `~/.vega/`.

## Use it

```sh
build/toolchain/bin/vrc run --manifest judge/sample/hello/vrc.json
```

A program is described by a `vrc.json` with its crates, the frameworks and C files that it links, and its lowest macOS version. `judge/sample/hello/vrc.json` is the smallest one, and `probes/mac/vrc.json` is an app with a window, Metal and sound. `vrc/README.md` explains the commands and options, and `vrc/PROVE.md` the proofs.

To use the compiler from another project, pin a release there and call its `vrc` with the manifest of your program. Nothing here has to know about your project.

## Install a release

A release `r<number>` has the toolchain ready to use: the compiler, `vrc`, the official formatter, the standard library with its sources and, if the release has them, its proofs. You need Xcode with the pinned version of clang, and Node.js 24 or later.

```sh
gh release download r1 --repo VegaLabsHQ/rattle-mac --pattern 'compiler-*.tar.xz'
shasum -a 256 compiler-*.tar.xz      # has to be the hash in the notes of the release
tar -xf compiler-*.tar.xz
cd compiler-*/
node pins/apple.ts                   # copies clang, the linker and the SDK out of your Xcode
shasum -a 256 manifest.json | cut -d ' ' -f 1 > installed.txt
```

The last line says that all files are there, and `vrc` refuses to work without it. `manifest.json` names every file with its SHA-256. Whenever `vrc` starts, it compares the files that it uses with that list, and the list of your copy of Apple's tools with the one that the release was made with. Before it runs one of those tools it compares them with their list too. The 40,000 files of the SDK take too long for that, so only `node pins/apple.ts` compares them. Each release has a folder of its own, so projects that pin different ones can build at the same time.

## Check a change

```sh
node judge/run.ts quick     # some minutes, before a push
node judge/run.ts change    # about 25 minutes, before a merge to main
```

The rules for changes are in `RULES.md`. Most documents besides this one are in Korean. All code, comments and messages are in English.

## License

Apache License 2.0 (`LICENSE`). `NOTICE` names the works that this one builds on, and `ORIGINS.md` each file that came from them.
