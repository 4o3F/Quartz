# 安装与使用说明

Quartz 是解压即用的单个程序，不需要安装程序，也不联网。

## 安装

1. 从 GitHub Release 下载 `quartz-<版本>-x86_64-pc-windows-msvc.zip`，可用同名 `.zip.sha256` 或压缩包内的 `SHA256SUMS` 核对完整性。
2. 解压到一个固定位置，例如 `%LOCALAPPDATA%\Programs\Quartz\`。之后不要再移动它；移动后需在设置里重新打开开机自启。
3. 双击 `quartz.exe`。Quartz 在托盘区出现图标并开始记录，点击图标打开界面。
4. 在 **设置 → 常规** 中打开 **开机自启**。它写入 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Quartz`，只影响当前用户，不需要管理员权限。

## 浏览器扩展

1. 运行 `deno task package-extension`，生成 `target/extension/chromium` 与 `target/extension/firefox`。
2. Chrome / Edge：打开扩展管理页，开启 **开发者模式**，点击 **加载已解压的扩展程序** 并选择 `target/extension/chromium`。
3. Firefox 正式版只安装经 Mozilla 签名的扩展，Quartz 以非公开（unlisted）方式自行分发：
   - 在 [AMO API 密钥页](https://addons.mozilla.org/developers/addon/api/key/) 生成密钥，设置环境变量 `AMO_JWT_ISSUER`（JWT 发行者）与 `AMO_JWT_SECRET`（JWT 密钥）后运行 `deno task sign-firefox`。脚本先重新打包，再上传、等待校验与自动签名，最后写出 `target/extension/quartz-firefox-<版本>.xpi`。AMO 已有同版本且内容相同时，脚本直接下载已签名文件；扩展改动后须先递增 `extension/manifest.firefox.json` 的 `version`，否则脚本报错。发布标签的 GitHub Release 草稿会自动附带签名后的 `.xpi`。
   - 把 `.xpi` 拖进 Firefox 窗口，或在 `about:addons` 的齿轮菜单中选择 **从文件安装附加组件**。安装时 Firefox 会请求“浏览活动”和“网站内容”的数据收集许可，数据只发给本机的 Quartz。
   - 开发调试仍可在 `about:debugging` 中选择 **临时加载** 并载入 `target/extension/firefox/manifest.json`，浏览器重启后失效。
4. 核心启动时会自动为 Chrome、Edge、Firefox 注册同目录的 `quartz-host.exe`。安装扩展后，只要 Quartz 正在运行即会自动连接，可在 **设置 → 浏览器** 查看连接状态。

## 数据

- 数据目录为 `%LOCALAPPDATA%\Quartz\`：`quartz.db` 为数据库，`logs\` 为日志，`backups\` 为备份。程序目录与数据目录分开，替换程序不会影响数据。
- **设置 → 数据** 可查看数据库位置与大小、立即备份、压缩数据库，以及按日期范围删除已结束的日子。
- **设置 → 记录** 可设置标题保留期；到期的窗口与网页标题会被清除，时长与应用记录保留。
- 删除数据和清除标题都不会修改已有备份；如需彻底清除，请同时删除 `backups\` 中对应的文件。

## 更新

1. 在托盘菜单中选择 **退出 Quartz**。
2. 用新版本的 `quartz.exe`（和 `quartz-host.exe`）覆盖旧文件。
3. 重新启动 `quartz.exe`。如果数据库需要升级，Quartz 会先在 `backups\` 中写一份 `pre-migrate-*.db` 备份再升级。

## 恢复备份

恢复前会检查 Quartz 的迁移记录、数据表、列和 SQLite 完整性。首次初始化生成的 `pre-migrate-0-*.db` 没有 Quartz 数据，无法用于恢复。

退出 Quartz 后，在命令行中运行：

```
quartz.exe restore-backup "%LOCALAPPDATA%\Quartz\backups\<备份文件>.db" --yes
```

不带 `--yes` 时只显示将要发生的操作并退出。恢复会用备份替换当前数据库，备份之后记录的数据会丢失。

## 卸载

1. 在 **设置 → 常规** 关闭开机自启。
2. 从托盘退出 Quartz，删除程序目录。
3. 如不再需要数据，删除 `%LOCALAPPDATA%\Quartz\`。
4. 如需清理浏览器 Native Messaging 注册表项，在命令行中运行：

```cmd
reg delete "HKCU\Software\Google\Chrome\NativeMessagingHosts\dev.4o3f.quartz" /f
reg delete "HKCU\Software\Microsoft\Edge\NativeMessagingHosts\dev.4o3f.quartz" /f
reg delete "HKCU\Software\Mozilla\NativeMessagingHosts\dev.4o3f.quartz" /f
```
