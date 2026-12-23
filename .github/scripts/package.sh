#!/usr/bin/env bash
# 把一次 release 构建的产物打包成发布页上的文件。由 .github/workflows/release.yml 调用，
# 也可以在本地试跑打包结果（先 cargo build --release -p cyp-gui -p cyp-cli）。
#
# 文件名不能随便改：程序的「自我更新」按这些名字去找新版本
# （crates/cyp-core/src/update.rs 的 BIN_NAME）。
#
#   CleanYourPhone-windows.zip          Windows 桌面版：程序 + 许可证 + 说明
#   CleanYourPhone-windows.exe          给自我更新用的裸程序
#   CleanYourPhone-macos.zip            Apple 芯片的 .app
#   CleanYourPhone-macos-intel.zip      Intel 芯片的 .app
#   CleanYourPhone-<os>.tar.gz          裸程序 + 许可证 + 说明；程序必须是第一项（自我更新只取第一项）
#   cyp-<os>.zip / .tar.gz              命令行版
#
# 用法：TARGET=<rust 三元组> bash .github/scripts/package.sh
# 本地试跑时产物默认不在 target/<三元组>/ 下，用 BIN_DIR 指过去：
#   BIN_DIR=target/release TARGET=x86_64-pc-windows-msvc bash .github/scripts/package.sh
set -euo pipefail

TARGET="${TARGET:?需要 TARGET}"
BIN_DIR="${BIN_DIR:-target/$TARGET/release}"
OUT="dist"
NAME="CleanYourPhone"
DOCS=(LICENSE NOTICE.md README.md)

case "$TARGET" in
  x86_64-pc-windows-msvc) OS="windows" ;;
  aarch64-apple-darwin) OS="macos" ;;
  x86_64-apple-darwin) OS="macos-intel" ;;
  x86_64-unknown-linux-gnu) OS="linux" ;;
  *) echo "不认识的 TARGET：$TARGET" >&2; exit 1 ;;
esac

EXE=""
[ "$OS" = windows ] && EXE=".exe"
for bin in "$NAME$EXE" "cyp$EXE"; do
  [ -f "$BIN_DIR/$bin" ] || { echo "找不到 $BIN_DIR/$bin，先跑 cargo build --release" >&2; exit 1; }
done

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
rm -rf "$OUT"
mkdir -p "$OUT" "$stage/gui" "$stage/cli"
cp "$BIN_DIR/$NAME$EXE" "$stage/gui/"
cp "$BIN_DIR/cyp$EXE" "$stage/cli/"
cp "${DOCS[@]}" "$stage/gui/"
cp "${DOCS[@]}" "$stage/cli/"

# macOS 的 tar 默认会把扩展属性也塞进归档（多出 ._ 文件），关掉
make_tar() {  # make_tar <输出文件> <目录> <文件…>
  local out="$1" dir="$2"
  shift 2
  if [ "$(uname -s)" = Darwin ]; then
    COPYFILE_DISABLE=1 tar --no-xattrs -czf "$out" -C "$dir" "$@"
  else
    tar -czf "$out" -C "$dir" "$@"
  fi
}

case "$OS" in
  windows)
    # Windows 自带 bsdtar，按扩展名自动选 zip 格式
    /c/Windows/System32/tar.exe -a -cf "$OUT/$NAME-windows.zip" -C "$stage/gui" .
    /c/Windows/System32/tar.exe -a -cf "$OUT/cyp-windows.zip" -C "$stage/cli" .
    # 自我更新直接下载整个程序
    cp "$BIN_DIR/$NAME.exe" "$OUT/"
    ;;

  linux)
    make_tar "$OUT/$NAME-linux.tar.gz" "$stage/gui" "$NAME" "${DOCS[@]}"
    make_tar "$OUT/cyp-linux.tar.gz" "$stage/cli" cyp "${DOCS[@]}"
    ;;

  macos*)
    version="$(sed -nE 's/^version = "(.+)"$/\1/p' Cargo.toml | head -n 1)"
    app="$stage/$NAME.app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    mv "$stage/gui/$NAME" "$app/Contents/MacOS/"
    cp "${DOCS[@]}" "$app/Contents/Resources/"

    # 图标源文件是 512×512，不做放大：最大到 256 的 @2x 和 512 的 1x
    iconset="$stage/$NAME.iconset"
    mkdir -p "$iconset"
    for size in 16 32 128 256; do
      sips -z "$size" "$size" resources/assets/icon.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
      sips -z $((size * 2)) $((size * 2)) resources/assets/icon.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
    done
    sips -z 512 512 resources/assets/icon.png --out "$iconset/icon_512x512.png" >/dev/null
    iconutil -c icns "$iconset" -o "$app/Contents/Resources/$NAME.icns"
    sed "s/@VERSION@/$version/g" .github/scripts/Info.plist > "$app/Contents/Info.plist"

    # 没有开发者证书，只能做临时签名（ad-hoc）：第一次打开仍要右键 → 打开
    codesign --force --sign - "$app"
    ditto -c -k --keepParent "$app" "$OUT/$NAME-$OS.zip"

    # 自我更新用的是裸程序的 tar 包
    cp "$app/Contents/MacOS/$NAME" "$stage/gui/"
    make_tar "$OUT/$NAME-$OS.tar.gz" "$stage/gui" "$NAME" "${DOCS[@]}"
    make_tar "$OUT/cyp-$OS.tar.gz" "$stage/cli" cyp "${DOCS[@]}"
    ;;
esac

# 自我更新只解出 tar 包的第一项，所以程序必须排在第一个（Windows 没有这一类文件）。
# 清单先写到文件再取第一行：直接接 head 会让 tar 收到 SIGPIPE，在 pipefail 下整个脚本跟着失败
shopt -s nullglob
for tarball in "$OUT/$NAME"-*.tar.gz; do
  tar -tzf "$tarball" > "$stage/list"
  first="$(head -n 1 "$stage/list")"
  if [ "$first" != "$NAME" ]; then
    echo "$tarball 的第一项是 $first，应该是 $NAME（自我更新只取第一项）" >&2
    exit 1
  fi
done

ls -la "$OUT"
