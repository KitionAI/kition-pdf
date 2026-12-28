#!/bin/sh
# Builds the PDF engine (bindings/wasm) to WebAssembly into public/engine, where the
# editor loads it from its own package. Needs wasm-pack.
# A test engine (tests/ci.mjs cache) sets KITION_PDF_ENGINE_OUT to build elsewhere, with the
# bindings' KITION_PDF_ENGINE_FEATURES (for example cache-diagnostics); it gets no fonts.
set -eu
web="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$web/.." && pwd)"
if toolchain="$(rustc --print sysroot 2>/dev/null)" && [ -d "$toolchain/lib" ]; then
  export DYLD_FALLBACK_LIBRARY_PATH="$toolchain/lib${DYLD_FALLBACK_LIBRARY_PATH:+:$DYLD_FALLBACK_LIBRARY_PATH}"
fi
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo/target}"
# A dependency that compiles C for the target needs a WebAssembly toolchain: Apple's clang cannot
# target WebAssembly, so use Homebrew's LLVM when it is there and no compiler is set.
if [ -z "${CC_wasm32_unknown_unknown:-}" ] && command -v brew >/dev/null 2>&1; then
  for formula in llvm@21 llvm; do
    llvm="$(brew --prefix "$formula" 2>/dev/null || true)"
    if [ -n "$llvm" ] && [ -x "$llvm/bin/clang" ]; then
      export CC_wasm32_unknown_unknown="$llvm/bin/clang" AR_wasm32_unknown_unknown="$llvm/bin/llvm-ar"
      break
    fi
  done
fi
# On Linux, the newest installed LLVM (/usr/lib/llvm-*).
if [ -z "${CC_wasm32_unknown_unknown:-}" ]; then
  llvm="$(ls -d /usr/lib/llvm-*/bin 2>/dev/null | sort -V | tail -n 1)"
  if [ -n "$llvm" ] && [ -x "$llvm/clang" ]; then
    export CC_wasm32_unknown_unknown="$llvm/clang" AR_wasm32_unknown_unknown="$llvm/llvm-ar"
  fi
fi
cd "$repo"
out="${KITION_PDF_ENGINE_OUT:-$web/public/engine}"
wasm-pack build bindings/wasm --target web --release --no-typescript --out-dir "$out" ${KITION_PDF_ENGINE_FEATURES:+-- --features "$KITION_PDF_ENGINE_FEATURES"}
rm -f "$out/.gitignore" "$out/package.json"
[ -z "${KITION_PDF_ENGINE_OUT:-}" ] || exit 0
# The files the kit brings that are not in the engine (kit.json `resources`), and their lock, where a
# page reads them that no host keeps them for: Droid Sans Fallback for Chinese, BIZ UDPGothic, BIZ
# UDMincho and Shippori Mincho for Japanese and Noto Sans Arabic, each once a PDF needs it. Not Noto CJK,
# which docs/development.md (Nothing from Adobe products) rules out.
node "${KITION_BASE_DIR:-$repo/../kition-base}/tools/resources.mjs" folder --kit "$repo" --out "$web/public"
