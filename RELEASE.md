# 发版

擦机用[语义化版本](https://semver.org/)：`v主版本.次版本.修订号`。版本号只有一处来源：
根目录 `Cargo.toml` 的 `workspace.package.version`，程序「关于」页显示的和应用内更新比较的都是它。

## 发一个新版本

1. **确认 CI 全绿**，需要真机验证的改动已经验过（见 `VERIFICATION.md`）。
2. **改版本号**：把 `Cargo.toml` 里的 `version` 改成新版本，跑一次 `cargo build` 让 `Cargo.lock` 跟上，
   和其它要发出去的改动一起提交、推送。
3. **打标签并推送**：

   ```bash
   git tag -a v1.0.0 -m "v1.0.0"
   git push origin v1.0.0
   ```

4. **等构建**。Release 工作流会在四个平台各构建一份（Windows、macOS Apple 芯片、macOS Intel、Linux），
   算好 `SHA256SUMS.txt`，然后**自动创建 Release 并把文件贴上去**。通常 10–15 分钟。
   Release 是构建完才创建的，所以不会出现「发布页有了、文件还没齐」的窗口。

   某个平台排不上 runner、被 GitHub 直接取消时（任务注释里写着 `not acquired by Runner`），在那次运行页面点
   **Re-run failed jobs**，已经成功的平台不会重跑。最难排的是 arm64 托管 runner（v1.0.0 那次连续 6 次、
   约两小时后才排上），所以 **Apple 芯片版是在 Intel runner 上交叉编译的**——和 Intel 版只差一个 `--target`，
   不再依赖 arm64 runner。Intel 的 macOS runner 在高峰时段同样会排队（见过等 10 分钟的，也见过 15 分钟没排上
   被取消的），所以这只少踩一种坑，不是万无一失；手动空跑别和 CI 的 macOS 检查撞在一起。
   代价是 CI 里运行不了这份产物，工作流改为按文件本身核对它的架构。

发布说明自动生成：固定的下载说明（`.github/release-notes.md`）加上两个标签之间的提交记录，
按 `feat` / `fix` / 其它分组。所以要保持 `feat(scope): …`、`fix(scope): …` 这样的提交标题。
想手写说明，就在构建完成后编辑 Release。

发布之后在「关于」页点一次「检查更新」，确认旧版本能认出新版本。

## 也可以先在网页上发布

在 GitHub 的 Releases 页新建并发布一个 Release（标签要是 `vX.Y.Z`，并且和 `Cargo.toml` 的版本一致），
同样会触发构建，构建完把文件贴到那个 Release 上，不动你写的说明。
区别是：从点下「Publish」到文件出现之间，发布页是空的，这段时间应用内更新会扑空。所以推荐用上面的推标签方式。

## 工作流会拦下的情况

- **标签和 `Cargo.toml` 的版本对不上。** 程序里内嵌的版本号就是 `Cargo.toml` 里这个，
  对不上的话应用内更新会一直提示「有新版本」（或者永远不提示）。
- **标签指向的不是擦机的提交。** 工作流会检查标签指向的提交里有没有 `data/`。标签要打在 `main`
  历史的提交上，一次只推一个，不要用 `--tags`：

  ```bash
  git push origin v1.0.0          # 只推这一个标签
  ```

## 想试跑构建但不想发布

Actions → Release → Run workflow。手动触发会走一遍四个平台的构建和打包，产物放在这次运行的
Artifacts 里，不会创建或改动任何 Release。改了打包脚本（`.github/scripts/package.sh`）之后先这样跑一次。

## 发了有问题的版本

发一个修订版（`v1.0.0` → `v1.0.1`），不要删掉有问题的 Release 或复用它的标签——
已经装了旧版本的人的应用内更新靠标签判断新旧。在有问题的 Release 说明顶部写明问题和解决办法。
