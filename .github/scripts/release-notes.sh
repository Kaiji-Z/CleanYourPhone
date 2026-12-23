#!/usr/bin/env bash
# 生成发布页正文：固定的下载说明（.github/release-notes.md）+ 两个标签之间的提交记录。
# 由 .github/workflows/release.yml 的 publish 作业调用；本地试跑：
#   bash .github/scripts/release-notes.sh main              # 自动找 main 之前最近的 v 标签
#   PREVIOUS=v1.3.1 bash .github/scripts/release-notes.sh main
#
# 直接推到 main 的提交没有 PR，GitHub 自动生成的说明会是一片空白，所以这里自己从提交记录里整理。
set -euo pipefail

CURRENT="${1:?用法：release-notes.sh <这次的标签或提交> [上一个标签]}"
PREVIOUS="${2:-${PREVIOUS:-}}"

if [ -z "$PREVIOUS" ]; then
  # 上一个版本：能到达这次提交的标签里，离它最近的那个 v 标签（只认本项目的 vX.Y.Z）
  PREVIOUS="$(git tag --list 'v[0-9]*.[0-9]*.[0-9]*' --merged "$CURRENT" --sort=-v:refname \
    | grep -vx "$CURRENT" | head -n 1 || true)"
fi

cat .github/release-notes.md
echo

if [ -z "$PREVIOUS" ]; then
  echo "## 更新内容"
  echo
  echo "这是擦机的第一个发布版本。"
  exit 0
fi

count="$(git rev-list --count --no-merges "$PREVIOUS..$CURRENT")"
echo "## 更新内容"
echo
echo "自 [$PREVIOUS](https://github.com/Kaiji-Z/CleanYourPhone/compare/$PREVIOUS...$CURRENT) 以来的 $count 个提交，"
echo "按提交类型分组（完整 diff 见上面的对比链接）："
echo
git log --reverse --no-merges --format='%s' "$PREVIOUS..$CURRENT" | awk '
  /^feat(\([^)]*\))?!?: /  { feat = feat "\n- " $0; next }
  /^fix(\([^)]*\))?!?: /   { fix = fix "\n- " $0; next }
  { other = other "\n- " $0 }
  END {
    if (feat != "") print "### 新增" feat "\n"
    if (fix != "") print "### 修复" fix "\n"
    if (other != "") print "### 其他" other "\n"
  }'
