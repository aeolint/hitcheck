#!/bin/sh
# hitcheck 的安装脚本 —— 自动认平台、下 xz 资产、校验 sha256。
#
# 为什么不让用户自己找资产：六个平台，名字长，下载完还要解压 —— 让人自己拼
# 这些是没必要的手工活。
#
# 用法：
#   curl -fsSL https://github.com/aeolint/hitcheck/releases/latest/download/install.sh | sh
#   # 装到指定目录
#   curl -fsSL .../install.sh | sh -s -- --prefix ~/.local/bin

set -eu

REPO="aeolint/hitcheck"
PREFIX="${PREFIX:-}"
VERSION="${VERSION:-latest}"

while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) PREFIX="$2"; shift 2 ;;
    --version) VERSION="$2"; shift 2 ;;
    -h|--help)
      echo "用法: install.sh [--prefix <目录>] [--version <tag>]"
      exit 0 ;;
    *) echo "不认识的参数: $1" >&2; exit 1 ;;
  esac
done

# ---- 认平台
os="$(uname -s)"
arch="$(uname -m)"

case "$os" in
  Darwin)
    case "$arch" in
      arm64|aarch64) asset="hitcheck-aarch64-apple-darwin" ;;
      x86_64|amd64) asset="hitcheck-x86_64-apple-darwin" ;;
      *) echo "不支持的 macOS 架构: $arch" >&2; exit 1 ;;
    esac
    ;;
  Linux)
    case "$arch" in
      x86_64|amd64) asset="hitcheck-x86_64-unknown-linux-musl" ;;   # 静态版，扔哪都能跑
      aarch64|arm64) asset="hitcheck-aarch64-unknown-linux-gnu" ;;
      *) echo "不支持的 Linux 架构: $arch" >&2; exit 1 ;;
    esac
    ;;
  *)
    echo "不支持的系统: $os（Windows 请用 cargo install hitcheck 或从 release 下 .exe.xz）" >&2
    exit 1
    ;;
esac

if [ "$VERSION" = "latest" ]; then
  base="https://github.com/$REPO/releases/latest/download"
  sums_url="https://github.com/$REPO/releases/latest/download/SHA256SUMS"
else
  base="https://github.com/$REPO/releases/download/$VERSION"
  sums_url="$base/SHA256SUMS"
fi

# ---- 装到哪
if [ -z "$PREFIX" ]; then
  if [ -d "$HOME/.local/bin" ]; then
    PREFIX="$HOME/.local/bin"
  else
    PREFIX="/usr/local/bin"
  fi
fi
mkdir -p "$PREFIX"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

echo "下载 $asset.xz ..."
if command -v curl >/dev/null 2>&1; then
  curl -fsSL "$base/$asset.xz" -o "$tmp/$asset.xz"
  curl -fsSL "$sums_url" -o "$tmp/SHA256SUMS"
elif command -v wget >/dev/null 2>&1; then
  wget -q "$base/$asset.xz" -O "$tmp/$asset.xz"
  wget -q "$sums_url" -O "$tmp/SHA256SUMS"
else
  echo "需要 curl 或 wget" >&2
  exit 1
fi

# ---- 校验：sha256 必须对得上
if command -v sha256sum >/dev/null 2>&1; then
  (cd "$tmp" && sha256sum -c --ignore-missing SHA256SUMS >/dev/null) || {
    echo "校验和不匹配 —— 下载坏了，重试一次？" >&2; exit 1; }
elif command -v shasum >/dev/null 2>&1; then
  expected="$(awk -v f="$asset.xz" '$2 == f {print $1}' "$tmp/SHA256SUMS")"
  actual="$(shasum -a 256 "$tmp/$asset.xz" | awk '{print $1}')"
  [ -n "$expected" ] && [ "$expected" = "$actual" ] || { echo "校验和不匹配" >&2; exit 1; }
else
  echo "没有 sha256sum / shasum，跳过校验" >&2
fi

# ---- 解压
if command -v xz >/dev/null 2>&1; then
  xz -dc "$tmp/$asset.xz" > "$PREFIX/hitcheck"
elif command -v unxz >/dev/null 2>&1; then
  unxz -c "$tmp/$asset.xz" > "$PREFIX/hitcheck"
else
  echo "需要 xz 才能解压（macOS: brew install xz；Debian: apt install xz-utils）" >&2
  exit 1
fi
chmod +x "$PREFIX/hitcheck"

echo "装好了: $PREFIX/hitcheck"
"$PREFIX/hitcheck" --help >/dev/null 2>&1 || true
echo "试一下: $PREFIX/hitcheck --docs ./docs --queries ./queries.txt --format json"
