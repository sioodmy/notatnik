{
  description = "Sputnik desktop and its per-user sync service";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forLinux = nixpkgs.lib.genAttrs systems;
    in
    {
      packages = forLinux (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          inherit (pkgs) lib;
          desktop = pkgs.callPackage ./desktop/packaging/package.nix {
            src = lib.fileset.toSource {
              root = ./.;
              fileset =
                lib.fileset.difference
                  (lib.fileset.unions [
                    ./assets
                    ./core
                    ./desktop
                  ])
                  (
                    lib.fileset.unions [
                      (lib.fileset.maybeMissing ./core/target)
                      (lib.fileset.maybeMissing ./desktop/target)
                    ]
                  );
            };
          };
        in
        {
          default = desktop;
          sputnik-desktop = desktop;
        }
      );

      apps = forLinux (system: {
        default = {
          type = "app";
          program = "${self.packages.${system}.default}/bin/sputnik-desktop";
        };
        sputnik-sync = {
          type = "app";
          program = "${self.packages.${system}.default}/bin/sputnik-sync";
        };
      });

      devShells = forLinux (system: {
        default = import ./shell.nix { pkgs = nixpkgs.legacyPackages.${system}; };
      });

      nixosModules.default =
        {
          config,
          lib,
          pkgs,
          ...
        }:
        let
          cfg = config.programs.sputnik;
        in
        {
          options.programs.sputnik = {
            enable = lib.mkEnableOption "Sputnik desktop and its per-user sync service";
            package =
              lib.mkPackageOption self.packages.${pkgs.stdenv.hostPlatform.system} "sputnik-desktop"
                { };
          };

          config = lib.mkIf cfg.enable {
            environment.systemPackages = [ cfg.package ];
            systemd.user.services.sputnik-sync = {
              description = "Sputnik background synchronization";
              wantedBy = [ "default.target" ];
              serviceConfig = {
                ExecStart = "${cfg.package}/bin/sputnik-sync";
                Restart = "on-failure";
                RestartSec = 5;
              };
            };
          };
        };
    };
}
