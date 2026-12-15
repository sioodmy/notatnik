{ pkgs ? import <nixpkgs> { } }:
let
  libs = with pkgs; [
    alsa-lib
    fontconfig
    openssl
    libxkbcommon
    wayland
    libxcb
    libX11
    vulkan-loader
    libGL
    stdenv.cc.cc.lib
  ];
in
pkgs.mkShell {
  nativeBuildInputs = with pkgs; [
    rustc cargo rustfmt clippy pkg-config actionlint llama-cpp
    (python3.withPackages (p: [ p.sympy p.numpy p.onnxruntime p.pillow p.tokenizers ]))
  ];
  buildInputs = libs;
  # wgpu, Wayland and X11 load some libraries at runtime.
  shellHook = ''
    export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath libs}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    export CARGO_BUILD_JOBS="''${CARGO_BUILD_JOBS:-2}"
  '';
}
