#!/bin/sh
# Roda a suite do nucleo Rust nesta maquina, que NAO tem cc nem zig no PATH.
#
# - O zig vem do pacote pip `ziglang` (ja instalado no servidor).
# - O cc-rs pede --target=x86_64-unknown-linux-gnu, que o zig 0.17 recusa;
#   o wrapper abaixo traduz para x86_64-linux-gnu.
# - nice 19 porque o servidor e compartilhado.
#
# Uso: sh app/roda-testes.sh [argumentos extras do cargo test]
set -eu

RAIZ=$(cd "$(dirname "$0")" && pwd)
ZIG=$(python3 -c 'import os, ziglang; print(os.path.join(os.path.dirname(ziglang.__file__), "zig"))')
TMP=${TMPDIR:-/tmp}/zig-cortex-desktop
mkdir -p "$TMP"

cat > "$TMP/cc.sh" <<'EOS'
#!/bin/bash
args=()
for a in "$@"; do
  case "$a" in
    --target=*-unknown-linux-gnu*) a="${a/-unknown-linux-gnu/-linux-gnu}" ;;
  esac
  args+=("$a")
done
exec "$ZIG_BIN" cc "${args[@]}"
EOS
cat > "$TMP/ar.sh" <<'EOS'
#!/bin/bash
exec "$ZIG_BIN" ar "$@"
EOS
chmod +x "$TMP/cc.sh" "$TMP/ar.sh"

echo "zig: $ZIG"
CC="$TMP/cc.sh" AR="$TMP/ar.sh" CXX="$TMP/cc.sh" \
ZIG_BIN="$ZIG" RUSTFLAGS="-C linker=$TMP/cc.sh" \
nice -n 19 cargo test --manifest-path "$RAIZ/Cargo.toml" --offline "$@"
