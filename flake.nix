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
          # Offline check of local Markdown links and anchors in `just check`.
          pkgs.lychee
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
          pkgs.ruff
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

            # Puts mbx's Cargo shim ahead of the shell's toolchain on any host
            # that set one up, so Cargo builds through mbx's shared compile
            # cache and managed target instead of writing unmanaged target/ dirs.
            # `setup --status` names the shim on its first line even when it is
            # missing, and its exit code also fails over unrelated setup, so
            # only the shim existing decides.
            if command -v mbx >/dev/null; then
              mbx_status=$(mbx setup --status 2>/dev/null || true)
              mbx_shim=$(printf '%s\n' "$mbx_status" | sed -n '1s/.*: //p')
              if [ -x "$mbx_shim" ]; then
                mbx_shim_dir=''${mbx_shim%/*}
                PATH=":$PATH:"
                PATH=''${PATH//":$mbx_shim_dir:"/:}
                PATH="$mbx_shim_dir:''${PATH#:}"
                export PATH="''${PATH%:}"
              fi
              unset mbx_status mbx_shim mbx_shim_dir
            fi
          '';
        };
      }
    );
}
