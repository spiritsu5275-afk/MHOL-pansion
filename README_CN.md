# MHOL-pansion v1.4（第一章）— 原生图形窗口 · `.rar`/`.ifs` 压缩包一步到位安装器（中英同步版）

基于 `0-mhgu-sdk` 单核架构打造的《怪物猎人 Online》大型模块化 MHGU 扩展包：**中英文共用 100% 同一套二进制、同一套避让号段、存档互通且可跨区联机**，并全面兼容 **MHGU Definitive Edition (v6.0.0+)**、边境、MH4G、MHXR 等主流整合包。

> **合规说明（零原作资产分发）**：本压缩包**不包含任何 Capcom / 腾讯 MHOL 原版模型、贴图、动作或音频文件**，仅包含原创 Rust 插件（`.nro`）、纯元数据双语配方与一键安装器。安装时须指向你本机自备的**合法 MHOL 2.0 客户端**。

---

## v1.4 更新亮点
- **`.rar` 压缩包一步到位（无需手动解压 `MHO_FullDirectory_Final.rar`，也不依赖私服 `mhobundle`）**：
  - GUI 新增「**选压缩包...**」按钮，可直接选择 `MHO_FullDirectory_Final.rar`（或选它所在的目录如 `E:\MHOL`）；安装器自动调用 7-Zip / WinRAR / Windows 内置 `tar.exe` 仅提取 `*.ifs` 并直读转换，后续运行秒级命中缓存，也支持勾选「装完删临时 `.ifs`」（`--clean-rar-cache`）释放空间。
  - 修复真实 MHOL `CryTek v0x0745`（20 字节分块表）`.chr` 解析，已实测直接从 `MHO_FullDirectory_Final.rar` 一次性零缓存合成全部 9 个怪物 ARC、5 个怪物图标、9 个任务与 `m80` 地图！
  - GUI 改为后台线程执行并实时刷新日志，解压 15 GB 压缩包期间窗口零卡死。
- **纯 Rust 直读原版 MHOL 2.0 IIPS `.ifs`（`nifs`）压缩包（零解包、零外部 DLL）**：
  - 玩家解压 `MHO_FullDirectory_Final.rar`（或运行 `mhobundle.exe` 安装完游戏）后，直接选择包含 `Bin\Client\IIPS\iipsdownload\base_000*.ifs` 的原版游戏目录即可，**无需再手动解包 20-30 GB `.ifs`**！
  - 修复真实 MHOL 2.0 客户端怪物路径校验（`em013a.chr` / `em013_skeleton.chr`、`em049.chr` / `em049_u01`、`em010_u02.chr`），放宽递归深度，并自动识别未解压的 `MHO_FullDirectory_Final.rar` 给出明确中文/英文提示。
- **纯 Rust 零缓存本地合成引擎**：
  - 直接基于本机 MHGU `romfs` 的 `m01n`/`m01` 零资产合成专属地图 **`m80`（旧沙漠【夜】）**。
  - 直接基于本机原版 MHGU 任务模板 + `recipes/quests_spec.json` 合成全部 **9 个第一章任务（`q16000101–q16000302`）**（零原版文本分发、7 语 GMD、清空旧 `u8` 图标槽位、全量 `60xxx` REM 报酬）。
  - 内置纯 Rust CryEngine 3 `.chr` → Switch `MOD 0xD4`、`.mtl`/`.dds` + `.png` → Switch `TEX`（支持 **PC 高清 2048px / 手机低显存 512px** 自动降采样）与 `FSB5` PCM16 → Switch DSP-ADPCM（`SRQR/SBKR`）转换器。
- **增量缓存状态检测**：重复运行安装器时仅秒级刷新插件与双语表、自动跳过未变更资产重编译（勾选“强制重编译资产”或命令行加 `--force` 可全量重建）。
- **原生 Win32 GUI 实时环境检测**：选择目录后即时显示平台（`MHGURecomp` / `Ryujinx` / `Switch`）、`romfs`、`Forge`、`0-mhgu-sdk` 与 `MHGU-DE` 共存状态。

---

## 第一章首发内容（3 组 / 6 只完整大怪 · 全员联机同步）
- **星龙 / 祸星龙 / 灭星龙**（`mhol-estrellian` + `mhol-maps` 旧沙漠【夜】`m80`）：3 大怪（6 形态）、4 任务（`16000101–16000104`）、38 素材、12 防具、33 武器、`MRS1` 联机。
- **电甲虫 & 绯甲虫**（`mhol-beetles`）：2 大怪、3 任务（`16000201–16000203`，含超特双虫风暴）、21 素材、8 防具、22 武器，**已补齐 `MRS1` 主客机联机与客机双虫风暴同步**。
- **葵盾蟹**（`mhol-aoi-hermitaur`）：1 大怪（含超特）、2 任务（`16000301–16000302`）、11 素材、4 防具、10 武器、`MRS1` 联机。

---

## 使用方法
1. 解压本压缩包到任意目录，双击运行 **`mhol-pansion-installer.exe`** 即可弹出原生 Windows 图形安装窗口（无需安装 Python / Rust，零黑框操作）。
2. 右上角可实时切换 **English / 简体中文**，选择安装模式：
   - **中文生态模式（CN Mode）**：仅安装 `mhol-*` 内容模块，**不覆盖**你已安装的 `0-mhgu-sdk` 与边境/探险/赖狩人等模组，并自动维护安全的 `load_order.txt` 顺序。
   - **英文开箱模式（EN Standalone）**：自动检测并静默部署随包校验锁定的 MIT 协议 `0-mhgu-sdk`（已装新版不覆盖），自动排查 MHGU-DE 共存条件并排序 `load_order.txt`。
3. 选择本机合法 MHOL 客户端目录与 MHGU 目录，勾选怪物与贴图档位（PC HD / 手机低清 Lite）点击一键安装即可。

### 命令行一键用法
```powershell
.\mhol-pansion-installer.exe --lang zh --mode cn --ol-client "D:\MHOL-2.0-Local" --gu-dir "D:\MHGU" --modules all --quality hd
```
可选参数：`--quality lite`（手机/Switch 512px）、`--force`（强制重编译）、`--local-asset-cache <路径>`（开发者快速重号通道）。

---

## 全局三方避让号段（锁死永不挪动）
- **专属地图**：`m80`（旧沙漠【夜】，已从 `m61` 迁出避开 MH4U `60..69` 与边境 `70..79`）
- **任务**：`16000101–16000302`（专段 `16000000–16999999`）
- **图标 (`u32`)**：`60130–60512`（彻底避开 DE `196–244`）
- **素材**：`60100–60310` · **防具/模型**：`60010–60053` · **武器**：`55100–55309`

> **从旧单怪测试版升级提示**：请先在游戏中卸下旧版星龙/电甲虫/葵盾蟹装备，并停用旧目录 `estrellian`、`zz-em149-beetles`、`zz-em151-crabs`、`zz-em151-aoi-hermitaur` 后再启用 MHOL-pansion。

## 署名与开源协议 (License & Credits)
- 本项目全部原创代码、安装器源码、配方与文档采用 **CC BY-NC-SA 4.0（署名-非商业性使用-相同方式共享 4.0 国际）** 协议发布，版权归 **`zeph`（`knivesphere`）** 所有：严禁任何形式的商用、倒卖、收费群/收费整合包/付费墙分发，衍生分发须保留署名并沿用相同协议（详见根目录 `LICENSE`）。
- 随包附带的 `0-mhgu-sdk` 运行时仍遵循其上游 MIT 协议（`recipes/runtime/0-mhgu-sdk/LICENSE-MIT.txt`，copyright `super-wzk` and `mhgu-mods` contributors）。
