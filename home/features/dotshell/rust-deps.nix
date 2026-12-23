# A crate's dependencies, compiled in a derivation of their own: a change of
# the crate's code then compiles the crate and nothing else (package.nix).
#
# Both builds must agree on all that cargo's fingerprints look at (toolchain,
# profile, features, env, the folders' names), or cargo quietly compiles
# everything again. The log says so when that happens.
#
# Only whoever compiles needs these. What is installed holds no reference to
# them, so a host that finds the package in the cache never asks for them.
{
  rustPlatform,
  runCommand,
  zstd,
}:
{
  pname,
  version,
  src,
  lockFile,
  env ? { },
}:
let
  imported = rustPlatform.importCargoLock { inherit lockFile; };
in
rec {
  # The crates' sources as one path, not hundreds: quick to fetch from a
  # cache. The name is what the build calls its copy, and cargo looks at it.
  cargoDeps = runCommand "cargo-vendor-dir" { } ''
    cp -rL --no-preserve=mode ${imported} $out
  '';

  # The target folder after building the dependencies, packed.
  target = rustPlatform.buildRustPackage {
    pname = "${pname}-deps";
    inherit version src cargoDeps env;
    nativeBuildInputs = [ zstd ];
    # Stand-ins for the code. None of what they compile to is kept.
    postPatch = ''
      mkdir -p src
      echo 'fn main() {}' | tee src/main.rs > build.rs
    '';
    doCheck = false;
    dontFixup = true;
    dontCargoInstall = true;
    installPhase = ''
      runHook preInstall
      find target -depth \( -name '${pname}-*' -o -name '${pname}' -o -name '${pname}.d' \) -exec rm -rf {} +
      tar --sort=name --mtime=@1 --owner=0 --group=0 --numeric-owner -cf - target | zstd -T0 -3 > $out
      runHook postInstall
    '';
  };

  # For the package's preBuild. One time stamp for all of it, newer than the
  # crates' sources: cargo goes by those.
  unpack = ''
    zstd -dc ${target} | tar -xf -
    touch .deps-stamp
    find target -exec touch -h -r .deps-stamp {} +
  '';

  # For its postBuild.
  check = ''
    again=$(find target -name '*.rlib' -newer .deps-stamp | wc -l)
    echo "dependencies compiled again: $again (should be 0)"
  '';
}
