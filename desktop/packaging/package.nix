{
  lib,
  stdenv,
  rustPlatform,
  pkg-config,
  makeWrapper,
  makeDesktopItem,
  copyDesktopItems,
  alsa-lib,
  fontconfig,
  openssl,
  libxkbcommon,
  wayland,
  libxcb,
  libX11,
  vulkan-loader,
  libGL,
  python3,
  llama-cpp,
  sherpa-onnx,
  ffmpeg-headless,
  glslang,
  src,
}:
let
  manifest = (builtins.fromTOML (builtins.readFile ../Cargo.toml)).package;
  runtimeLibraries = [
    alsa-lib
    fontconfig
    libxkbcommon
    wayland
    libxcb
    libX11
    vulkan-loader
    libGL
    stdenv.cc.cc.lib
  ];
  python = python3.withPackages (p: [
    p.sympy
    p.numpy
    p.onnxruntime
    p.pillow
    p.tokenizers
  ]);
in
rustPlatform.buildRustPackage {
  pname = manifest.name;
  inherit (manifest) version;
  inherit src;

  cargoLock.lockFile = ../Cargo.lock;
  cargoLock.outputHashes."mathtosvg-0.1.0" = "sha256-ukok0gLqZGZPirE8sFpkJBEkXznMVt1QuQcxJS8csgM=";
  cargoRoot = "desktop";
  buildAndTestSubdir = "desktop";

  nativeBuildInputs = [
    pkg-config
    makeWrapper
    copyDesktopItems
  ];
  buildInputs = runtimeLibraries ++ [ openssl ];

  desktopItems = [
    (makeDesktopItem {
      name = "sputnik-desktop";
      desktopName = "Sputnik";
      exec = "sputnik-desktop";
      icon = "sputnik-desktop";
      categories = [ "Office" ];
    })
  ];

  postInstall = ''
    install -d "$out/libexec/sputnik/sheet/ocr_data"
    mv "$out/bin/sputnik-desktop" "$out/bin/sputnik-sync" "$out/libexec/sputnik/"
    install -m644 desktop/sheet/{math_engine,latex_to_math,ocr_engine,ocr_mlx_server,ocr_runtime,ocr_worker,polish_ocr}.py \
      desktop/sheet/requirements.txt "$out/libexec/sputnik/sheet/"
    cp -r desktop/sheet/ocr_data/. "$out/libexec/sputnik/sheet/ocr_data/"
    install -m644 desktop/assets/proofreading/context-gru/valid-forms.gz "$out/libexec/sputnik/sheet/ocr_data/"

    install -Dm644 assets/icon.svg "$out/share/icons/hicolor/scalable/apps/sputnik-desktop.svg"
    install -d "$out/share/licenses/sputnik/proofreading"
    install -m644 desktop/assets/fonts/*-LICENSE.txt "$out/share/licenses/sputnik/"
    install -m644 desktop/assets/proofreading/*-LICENSE.txt "$out/share/licenses/sputnik/proofreading/"
    install -m644 desktop/sheet/ocr_data/README.md "$out/share/licenses/sputnik/proofreading/KWJP-README.md"

    makeWrapper "$out/libexec/sputnik/sputnik-desktop" "$out/bin/sputnik-desktop" \
      --prefix LD_LIBRARY_PATH : "${lib.makeLibraryPath runtimeLibraries}" \
      --prefix PATH : "${
        lib.makeBinPath (
          [
            python
            llama-cpp
            sherpa-onnx
          ]
          ++ lib.optionals stdenv.hostPlatform.isAarch64 [
            ffmpeg-headless
            glslang
          ]
        )
      }"
    ln -s "$out/libexec/sputnik/sputnik-sync" "$out/bin/sputnik-sync"

    install -Dm644 desktop/packaging/sputnik-sync.service "$out/lib/systemd/user/sputnik-sync.service"
    substituteInPlace "$out/lib/systemd/user/sputnik-sync.service" --replace-fail @daemon@ "$out/bin/sputnik-sync"
  '';

  meta = {
    description = "Sputnik desktop notes and background P2P synchronization";
    mainProgram = "sputnik-desktop";
    platforms = [
      "x86_64-linux"
      "aarch64-linux"
    ];
  };
}
