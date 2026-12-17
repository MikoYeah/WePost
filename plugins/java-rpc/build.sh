#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"

VERSION="$(node -e "console.log(require('./plugin.json').version)")"
OUT_DIR="$SCRIPT_DIR/dist"
STAGE_DIR="$OUT_DIR/java-rpc"
ZIP_PATH="$OUT_DIR/wepost-plugin-java-rpc-${VERSION}.zip"

echo "==> Building wepost-plugin-java-rpc v${VERSION} (JDK 8+)..."
mvn -q clean package -DskipTests

rm -rf "$STAGE_DIR" "$ZIP_PATH"
mkdir -p "$STAGE_DIR"

cp "$SCRIPT_DIR/plugin.json" "$STAGE_DIR/plugin.json"
cp "$SCRIPT_DIR/target/wepost-plugin-java-rpc.jar" "$STAGE_DIR/wepost-plugin-java-rpc.jar"

(
  cd "$OUT_DIR"
  zip -qr "$ZIP_PATH" "java-rpc"
)

echo "==> Package ready: $ZIP_PATH"
ls -lh "$ZIP_PATH"
