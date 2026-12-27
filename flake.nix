{
  description = "Web Transport development environment";

  inputs = {
    # quest's nixpkgs, so every repository's dev shell gets the same C compiler and mbx
    # shares build scripts, proc-macros, and the crates built on them across repositories.
    nixpkgs.follows = "quest/nixpkgs";
    # Quest serves its guide and skills; the repository keeps only skill stubs.
    quest.url = "github:kixel-ai/quest";
  };

  outputs =
    {
      self,
      nixpkgs,
      quest,
      ...
    }:
    quest.lib.mkFlake {
      inherit self nixpkgs;

      # Keep the toolchain small while retaining every component used by local and CI checks.
      rust = {
        targets = [ "wasm32-unknown-unknown" ];
        extensions = [
          "clippy"
          "rustfmt"
          "rust-src"
          "rust-analyzer"
        ];
      };
      # The Python preset would add pyright and pytest. Keep the repository's explicit Python
      # tools below without enabling those extra packages.
      python = false;
      # The repository checks each crate with its own cargo fmt edition. Keep Rust formatting
      # out of the shared treefmt wrapper so `nix fmt` cannot rewrite those files incompatibly.
      fmt = {
        programs.rustfmt.enable = false;
      };

      perSystem =
        { pkgs, system, ... }:
        {
          # Validate quests without realizing the full development shell.
          packages.quest = quest.packages.${system}.default;

          shell = {
            packages = [
              pkgs.cargo-edit
              pkgs.cargo-hack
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
              # boring-sys needs both libclang and the toolchain header paths.
              pkgs.rustPlatform.bindgenHook
              # Node runtime tests and NPM publishing.
              pkgs.nodejs_24
            ];

            shellHook = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
              # Linux Python extension wheels need the compiler's C++ runtime.
              export LD_LIBRARY_PATH="${pkgs.stdenv.cc.cc.lib}/lib''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
            '';
          };
        };
    };
}
