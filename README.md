# 星纬导航 · StarNav

Windows x64 上的《星际公民》二维地表导航工具。选一个地标或任意地面位置，比较地面设施、轨道标记（OM）和当前位置三种出发参考。开始导航后，大地图与置顶小地图共用同一个窗口和目的地。

## 安装和启动

玩家初次安装只需要 `StarNav-0.1.1-Setup.exe`，完成后直接打开 `StarNav.exe`。使用本仓库时直接双击 [StarNav/StarNav.exe](StarNav/StarNav.exe)，保留整个 `StarNav` 目录。不用 CMD、Python、Rust 或编译工具。

- 浏览星系，点击行星或卫星，或直接输入中英文地名、编号和别名。`Shift` + 左键可选图标下的地面。选点只预览路线，确认后才改道。右键可收藏地点或生成离线航标。
- 右键空地只收藏水平位置；右键玩家图标收藏右键时的位置和实测基准高度。
- 在游戏中发送 `/showlocation` 可更新一次位置。需要连续定位时，先在游戏控制台打开 `r_DisplayInfo 1`，再开启「连续定位」。右上角坐标行在本机处理。位置无法确定时可选择定位范围。
- 点进十字军本星展开奥里森平台航图。按「全图」看整颗星球，按「奥里森」回到平台区。「图层 → 云层」只影响十字军；云纹是自绘背景，地点按实际坐标标注。
- 星系和行星系采用静态 XY 俯视，尼克斯只开放 Nyx I。跨星系航行和量子路线仍由游戏负责。Pyro V 使用经纬网与地点参考；ArcCorp 图显示城区材质分布，不表示道路或楼层。Fuego 的经度按固定相位估算。

## 仓库内容

| 位置 | 内容 |
|---|---|
| `StarNav/` | 主程序、`capture/PanelReader.exe` 采集程序、Windows 所需运行库及 `licenses/` 声明。 |
| `StarNav/data/` | 自制彩色底图、奥里森局部云图、Nyx I 湿地层和地点实例表。 |
| `StarNav/ocr/` | PP-OCRv6 Medium 模型、字典与 ONNX Runtime。 |
| `app/` | Rust、Slint、C++、C# 源码，原创星图、图标、构建脚本、Cargo 依赖清单和 ONNX Runtime 头文件。 |
| `app/data/` | 编译内嵌的星系、地点和中英文名称表，以及离线制表用的 Nyx I 实例。 |
| `app/tools/catalog/` | 制图、地点制备、词表拼接脚本。正常运行和编译均不需要重画。 |

## 修改代码后重新编译

Windows x64 需要 Rust MSVC 工具链、Visual Studio C++ 构建工具、Windows SDK 与 .NET Framework 4.x 编译器。仓库已附运行资源，不另存一份大地图和模型。在仓库根目录运行：

```powershell
powershell.exe -NoProfile -File .\app\tools\build-starnav.ps1 -ProgramOnly
```

命令在 `StarNav/` 下更新主程序、采集程序和声明，沿用已有的地图、模型与运行库。启动时后台检查一次，也可在「更多 → 检查更新」查看当前版本。默认更新源为 `Walkersifolia/StarNav` 的最新正式 Release，客户端匿名读取，私有仓库的发布信息对它不可见。提交代码不触发升级。

## 生成安装包与增量包

在有发布签名身份的本机，用 PowerShell 7 执行 `.\app\tools\package-starnav.ps1`。将同版程序和资源打成 `dist/StarNav-版本-Setup.exe`，不包含 `personal/`。首次运行会创建当前 Windows 用户专用的项目自签名身份 `StarNav-signing.dpapi`，不上传该文件。其他电脑新建的身份不能签发原用户的更新。

下一版本从 0.1.1 升级时，传入 `-FromVersion '0.1.1'` 同时生成只含主程序和采集组件的增量包。资源变动时用 `-ChangedFiles 'data/daymar.webp','data/yela.webp'` 指定所有变化的资源。完整包和增量包作为同一正式 Release 的附件。星纬优先选对应的增量包；没有匹配项时提示完整包大小。用户点「更新并重启」后，安装程序等待星纬退出，覆盖对应文件并重开星纬。0.1.0 未嵌入签名身份，需要手动安装一次。

## 只更新地图

制图使用 Python、NumPy 和 Pillow；V4 与 ArcCorp 另需 zstandard 和本机游戏包，V4 还使用 StarBreaker。输入路径见 `app/tools/catalog/terrain.py`。在根目录设置工作目录，然后执行所需的一条制图命令：

```powershell
$env:TEMP = $env:TMP = $env:TMPDIR = (New-Item -ItemType Directory -Force .\app\target\scratch).FullName
$env:DOTNET_BUNDLE_EXTRACT_BASE_DIR = $env:DOTNET_CLI_HOME = $env:TEMP
python.exe -B .\app\tools\catalog\terrain.py daymar
python.exe -B .\app\tools\catalog\arccorp.py
python.exe -B .\app\tools\catalog\crusader.py
```

从 `app/data/` 的 PNG 母版用 `python.exe -B .\app\tools\catalog\pack_maps.py daymar` 生成 `StarNav/data/daymar.webp`。十字军同时传入 `crusader orison`。Nyx I 和湿地层保持原来的 PNG。只改图像、不改投影或内嵌数据时无需重新编译。

## 许可证与来源

StarNav 自有代码采用 [MIT 许可证](LICENSE)，版权归 WalkerTian 所有。该许可不涵盖第三方组件、模型、游戏数据、地点目录、译文或底图。

地点与天体参数参考 [StarMap](https://starmap.space/)。软件使用 Slint、PP-OCRv6 Medium 和 ONNX Runtime，组件出处见 [components.txt](app/native/components.txt)。第三方代码、模型、游戏资料和译文的权利分别归各自权利人所有。

StarNav 是 WalkerTian 开发的非官方社区工具。
