{
  description = "Web Transport development environment";

  inputs = {
    # quest's nixpkgs, so every repository's dev shell gets the same C compiler and mbx
    # shares build scripts, proc-macros, and the crates built on them across repositories.
    nixpkgs.follows = "quest/nixpkgs";
    flake-utils.url = "github:numtide/flake-utils";
    # Quest serves its guide and skills; the repository keeps only skill stubs.
    quest = {
      url = "github:kixel-ai/quest";
      inputs.flake-utils.follows = "flake-utils";
    };
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      flake-utils,
      rust-overlay,
      quest,
      ...
    }:
    flake-utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = import nixpkgs {
          inherit system;
          overlays = [ (import rust-overlay) ];
        };

        # `minimal` rather than `default`, which adds 750 MB of offline docs to
        # every CI job's download.
        rust-toolchain = pkgs.rust-bin.stable.latest.minimal.override {
          extensions = [
            "clippy"
            "rustfmt"
            "rust-src"
            "rust-analyzer"
          ];
          targets = [ "wasm32-unknown-unknown" ];
        };

        quest-cli = quest.packages.${system}.default;

        tools = [
          # On macOS the shell's apple-sdk puts xcbuild's xcrun ahead of Apple's, so
          # /usr/bin/git, an xcrun shim, fails with "tool 'git' not found".
          pkgs.git
          quest-cli
          rust-toolchain
          pkgs.cargo-shear
          pkgs.cargo-sort
          pkgs.cargo-edit
          pkgs.cargo-hack
          pkgs.just
          pkgs.bun
          # The CLI has to supply the same bindgen schema as the `wasm-bindgen`
          # crate the workspace links, or `just harness` aborts rather than
          # emitting bad bindings. Schemas span several releases -- 0.2.126
          # declares 0.2.122 -- so this pins a known-good release rather than
          # implying release equality. nixpkgs follows its own default, which
          # drifts independently, hence the explicit version.
          #
          # The WASM package pins its harness dev-dependency to this release;
          # update both together. Published library consumers keep a broad range.
          pkgs.wasm-bindgen-cli_0_2_130
          # Localhost certificate generation for the browser harness.
          pkgs.openssl
          pkgs.xxd
          pkgs.python312
          pkgs.uv
          pkgs.pkg-config
          pkgs.cmake
          # Required to compile boringssl (via bindgen loading libclang)
          pkgs.llvmPackages.libclang.lib
          # Node runtime tests and NPM publishing.
          pkgs.nodejs_24
        ];
      in
      {
        # Validate quests without realizing the full development shell.
        packages.quest = quest-cli;

        devShells.default = pkgs.mkShell {
          packages = tools;

          shellHook = ''
            # Point bindgen at Nix's libclang; otherwise clang-sys may load a host
            # LLVM (such as a CI runner's) whose dependencies the shell lacks.
            export LIBCLANG_PATH=${pkgs.llvmPackages.libclang.lib}/lib
            # Linux Python extension wheels also need the compiler's C++ runtime.
            export LD_LIBRARY_PATH=${
              pkgs.lib.makeLibraryPath (
                [ pkgs.llvmPackages.libclang.lib ]
                ++ pkgs.lib.optionals pkgs.stdenv.isLinux [ pkgs.stdenv.cc.cc.lib ]
              )
            }:$LD_LIBRARY_PATH
          '';
        };
      }
    );
}
