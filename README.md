# 星纬导航 · StarNav

Windows x64 上的《星际公民》二维地表导航工具。选一个地标或任意地面位置，比较地面设施、轨道标记（OM）和当前位置三种出发参考。开始导航后，大地图与置顶小地图共用同一个窗口和目的地。

## 使用

- 在配齐资源的本机版本中双击 `StarNav.exe`。浏览星系，点击行星或卫星，或直接输入中英文地名、编号和别名。`Shift` + 左键可选图标下的地面。
- 在游戏中发送 `/showlocation` 可更新一次位置。需要连续定位时，先在游戏控制台打开 `r_DisplayInfo 1`，再主动开启「连续定位」。右上角坐标行在本机处理。位置无法确定时可选择定位范围。
- 选点只预览路线。途中查看另一个地点不会改道；须明确确认更换目的地。右键可收藏地点或生成离线航标。
- 星系和行星系采用静态 XY 俯视，尼克斯只开放 Nyx I。跨星系航行和量子路线仍由游戏负责。Crusader 和 Pyro V 使用经纬网与地点参考；ArcCorp 图显示城区材质分布，不表示道路或楼层。Fuego 的经度按固定相位估算。

## 这份源码包含什么

本版产品源码、原创星图 SVG、Windows 图标及本机构建文件。**不是可直接运行的玩家包**。地点目录、游戏译文、地表图和第三方模型、运行库需由构建者另行取得相应使用权并提供。本项目不随源码分发这些数据，也不在构建时自动抓取它们。

### 构建输入

Windows x64、Rust MSVC 工具链、Visual Studio C++ 构建工具、Windows SDK 与 .NET Framework 4.x 编译器。按 `app/Cargo.lock` 使用 Rust 依赖。以下均相对于 `app/`：

| 路径 | 用途 |
|---|---|
| `data/starmap.json` | 地点与天体目录。`bodies` 按 `src/bodies.rs` 的稳定 ID 索引。天体包含 `center_m`、`radius_m`、`grid_m`、`om_m`、`period_h`、`phase_deg`、`raw_oc`、`locations` 和 `records`。地表地点使用 `id`、`entity_id`、`en`、`kind`、`aliases`、`qt` 和天体局部米坐标 `xyz_m`。 |
| `data/nyx1.json` | Nyx I 天体的本地地点实例表，使用 `locations` 数组与完整实例 ID。 |
| `data/nyx1-names.json`、`data/starmap-names.json` | 编译内嵌的地名资料。`names` 按实例 ID 保存中文名，`entries` 保存英文、同键词段和别名，`celestials` 保存天体译名。 |
| `data/terrain.png`、`data/wetland.png`、`data/<天体 ID>.png` | 北向上、等距经纬的 2:1 图层，切口见 `src/bodies.rs`，所需文件见 `tools/build-starnav.ps1`。 |
| `third_party/pp-ocrv6-medium/` | PP-OCRv6 Medium 的 `inference.onnx` 和 `inference.yml`。 |
| `third_party/onnxruntime-1.23.2/` | `include/` 下的原生头文件、`capi/onnxruntime.dll`、`LICENSE` 与 `ThirdPartyNotices.txt`。 |

从此目录使用新的 PowerShell 进程运行：

```powershell
powershell.exe -NoProfile -File .\app\tools\build-starnav.ps1
```

生成的运行目录为 `StarNav/`，可执行文件为 `StarNav/StarNav.exe`。本机构建默认不绑定更新仓库。发布者可传 `-Repository owner/repo` 和 `-PublisherSha256` 指定发布仓库和签名证书指纹。应用只在玩家同意后下载安装。

## 许可证与来源

StarNav 自有代码采用 [MIT 许可证](LICENSE)，版权归 WalkerTian 所有。该许可不涵盖第三方组件、模型、游戏数据、地点目录、译文或底图。

地点与天体参数参考 [StarMap](https://starmap.space/)。软件使用 Slint、PP-OCRv6 Medium 和 ONNX Runtime，组件出处见 [components.txt](app/native/components.txt)。第三方代码、模型、游戏资料和译文的权利分别归各自权利人所有。

StarNav 是 WalkerTian 开发的非官方社区工具。
