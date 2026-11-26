//! 规则表：每类组件的白话说明、建议（可以删 / 看情况 / 别删）和卸载途径。
//! 建议的理由来自扫描到的事实（几个项目在用、是不是默认、有没有更新的版本）；规则表不认识的显示“未识别，建议保持现状”。

use std::cmp::Ordering;

use super::{cmp_version, Advice, EnvInstall, EnvUninstall, EnvUsage, Inst, Kind, Route, UninstallKind};
use crate::util::display_path;

pub fn uninstall_info(r: &Route) -> EnvUninstall {
    let (kind, label, needs_admin) = match r {
        Route::Uninstaller { machine, .. } => (UninstallKind::Uninstaller, "用系统卸载程序", *machine),
        Route::Pymanager { .. } => (UninstallKind::Pymanager, "用 Python 安装管理器卸载", false),
        Route::VsInstaller => (UninstallKind::VsInstaller, "在 Visual Studio Installer 里修改", true),
        Route::Rustup => (UninstallKind::Rustup, "用 rustup self uninstall", false),
    };
    EnvUninstall { kind, label: label.into(), needs_admin }
}

fn kind_label(k: Kind) -> &'static str {
    match k {
        Kind::Python => "Python",
        Kind::Node => "Node.js",
        Kind::Java => "Java",
        Kind::Go => "Go",
        Kind::Rust => "Rust",
        Kind::Dotnet => ".NET",
        Kind::Android => "安卓组件",
        Kind::System => "系统组件",
    }
}

fn main_command(k: Kind) -> &'static str {
    match k {
        Kind::Python => "python",
        Kind::Node => "node",
        Kind::Java => "java",
        Kind::Go => "go",
        _ => "",
    }
}

fn newer<'a>(i: &Inst, inv: &'a [Inst]) -> Option<&'a Inst> {
    let v = i.version.as_deref()?;
    inv.iter()
        .filter(|x| x.rule == i.rule && x.version.as_deref().is_some_and(|w| cmp_version(w, v) == Ordering::Greater))
        .max_by(|a, b| cmp_version(a.version.as_deref().unwrap_or(""), b.version.as_deref().unwrap_or("")))
}

/// （说明, 建议, 理由）
pub fn describe(i: &Inst, used: &[EnvUsage], default_for: &[String], inv: &[Inst]) -> (String, Advice, String) {
    let n = used.len();
    let cmds = default_for.join("、");
    let in_use = format!("{n} 个项目在用。");
    let count = |rule: &str| inv.iter().filter(|x| x.rule == rule).count();
    let usage_or = |default_advice: Advice, idle: &str| -> (Advice, String) {
        if n > 0 {
            (Advice::Keep, in_use.clone())
        } else if !default_for.is_empty() {
            (default_advice, format!("敲 {cmds} 时运行的就是它。"))
        } else {
            (Advice::Check, idle.to_string())
        }
    };
    let (desc, (advice, why)): (String, (Advice, String)) = match i.rule {
        "python" => {
            let managed = i.py.as_ref().is_some_and(|p| p.managed);
            let desc = if managed {
                "Python 解释器，由官方的 Python 安装管理器安装和管理。"
            } else if i.source == "应用商店" {
                "从应用商店装的 Python 解释器。"
            } else {
                "Python 解释器，用来运行 .py 脚本和 pip 装的包。"
            };
            let r = if n > 0 {
                (Advice::Check, format!("有 {n} 个项目用到它。要删的话，先让这些项目改用别的版本（.venv 要用新版本重建）。"))
            } else if !default_for.is_empty() {
                (Advice::Check, format!("敲 {cmds} 时运行的就是它。删掉以后这些命令会改用别的版本，或者找不到。"))
            } else {
                (Advice::Check, "没有已登记的项目用到它，也不是默认版本。自己写的脚本、pipx 装的工具如果用的是它，删之前先确认。".into())
            };
            (desc.into(), r)
        }
        "python-uv" => (
            "uv 下载的 Python，给 uv 管理的项目和工具用。".into(),
            if n > 0 {
                (Advice::Check, in_use.clone())
            } else {
                (Advice::Check, format!("没有已登记的项目用到它。不用的话可以运行 uv python uninstall {} 删除。", i.version.as_deref().unwrap_or("")))
            },
        ),
        "pylauncher" => {
            let has_manager = inv.iter().any(|x| x.py.as_ref().is_some_and(|p| p.manager));
            (
                "旧版的 py 命令：按版本号挑一个 Python 来运行。它不认识 py list、py install 这些新命令。".into(),
                if has_manager {
                    (Advice::Safe, "Python 安装管理器自带新版 py 命令。删掉旧的以后，py 由安装管理器接管，现有的 Python 都还能用。".into())
                } else {
                    (Advice::Keep, "py 命令靠它按版本号挑 Python。没有装 Python 安装管理器时别删。".into())
                },
            )
        }
        "pymanager" => {
            let k = inv.iter().filter(|x| x.py.as_ref().is_some_and(|p| p.managed)).count();
            let lead = if k > 0 { format!("有 {k} 个 Python 归它管。") } else { String::new() };
            (
                "官方的 Python 版本管理工具，可以安装、卸载、切换 Python 版本。".into(),
                (Advice::Keep, format!("{lead}卸载它不会删掉 Python，但 py、python 这些命令会失效。它是从应用商店装的，要卸载请到 Windows 设置 → 应用。")),
            )
        }
        "node" => ("JavaScript 运行环境，前端项目、Electron、Vite 这些都靠它。".into(), usage_or(Advice::Keep, "没有已登记的项目用到它。")),
        "found" => {
            let label = kind_label(i.kind);
            match &i.host {
                Some(h) => {
                    let tail = if default_for.is_empty() {
                        format!("它在 PATH 里排在后面，不影响你敲 {}。", main_command(i.kind))
                    } else {
                        format!("敲 {cmds} 时运行的就是它。")
                    };
                    (format!("{h} 这个程序自己带的一份 {label}，给它内部用。"), (Advice::Keep, format!("是 {h} 的一部分，要删就卸载 {h}。{tail}")))
                }
                None => (format!("在 PATH 里找到的 {label}，规则表里没有它。"), (Advice::Keep, "未识别，建议保持现状。".into())),
            }
        }
        "java" => ("Java 开发工具包，编译和运行 Java 程序。".into(), usage_or(Advice::Check, "没有已登记的项目用到它。")),
        "jbr" => (
            "Android Studio 自带的 Java，给它自己和安卓项目的编译工具 Gradle 用。".into(),
            (
                Advice::Keep,
                if default_for.is_empty() {
                    "是 Android Studio 的一部分。它没有加进 PATH，终端里敲 java 用不到它，这是正常的。".into()
                } else {
                    "是 Android Studio 的一部分。".into()
                },
            ),
        ),
        "go" => ("Go 语言的编译器和工具。".into(), usage_or(Advice::Check, "没有已登记的项目用到它。")),
        "rust" => ("Rust 编译器和 cargo，装在你的用户目录里（.rustup 和 .cargo）。".into(), usage_or(Advice::Check, "没有已登记的项目用到它。")),
        "dotnet-sdk" => {
            let r = if n > 0 {
                (Advice::Keep, in_use.clone())
            } else if i.source == "Visual Studio" {
                (Advice::Check, "是 Visual Studio 装的，还要用 Visual Studio 就别删。".into())
            } else if let Some(nw) = newer(i, inv) {
                (Advice::Safe, format!("已经有更新的 {}，没有项目指定要用 {}（global.json）。", nw.version.as_deref().unwrap_or(""), i.version.as_deref().unwrap_or("")))
            } else {
                (Advice::Check, "没有已登记的项目用到它。".into())
            };
            ("写 C# 程序用的开发包。".into(), r)
        }
        "dotnet-rt" => ("用 C# 写的软件运行时需要的库（桌面版、ASP.NET）。".into(), (Advice::Keep, "很多软件运行要用它，删了那些软件会打不开。".into())),
        "dotnet-workloads" => (
            "用 C# 写安卓、iOS 应用的开发包（.NET MAUI），安装 Visual Studio 时勾选“.NET 多平台应用 UI 开发”带进来的。".into(),
            if n > 0 {
                (Advice::Check, in_use.clone())
            } else {
                (Advice::Safe, "没有已登记的项目是 .NET MAUI 或安卓 C# 项目。在 Visual Studio Installer 里取消勾选这个工作负载即可，不要一个个单独删。".into())
            },
        ),
        "android-sdk" => (
            "安卓开发工具包：各版本的系统库、编译工具、模拟器、adb 调试工具。".into(),
            if n > 0 {
                (Advice::Check, format!("{n} 个项目在用。里面的旧版本可以在 Android Studio 的 SDK Manager 里单独删。"))
            } else {
                (Advice::Check, "没有已登记的安卓项目在用。不再做安卓开发的话，先卸载 Android Studio，再手动删掉这个文件夹。".into())
            },
        ),
        "android-studio" => (
            "官方的安卓开发工具。".into(),
            if n > 0 { (Advice::Check, format!("{n} 个项目是安卓项目。")) } else { (Advice::Check, "没有已登记的安卓项目。".into()) },
        ),
        "netnative" => (
            "编译旧式 UWP 应用（Windows 商店应用）的工具。".into(),
            (Advice::Check, "没有项目用到时，在 Visual Studio Installer 里取消勾选“通用 Windows 平台开发”即可。".into()),
        ),
        "vcredist" => (
            "用 C++ 写的软件运行时需要的库。游戏、驱动面板、开发工具装的时候会顺带装上自己要的那一版，所以会有很多个年份。".into(),
            (Advice::Keep, "Windows 不记录哪个软件用哪一版，删了可能导致某个软件打不开，建议保留。".into()),
        ),
        "vs" => (
            "微软的集成开发环境，写 C#、C++ 用。".into(),
            (Advice::Check, "还在用 Visual Studio 写代码就留着；不用了可以在 Visual Studio Installer 里卸载。".into()),
        ),
        "buildtools" => {
            let k = count("buildtools");
            let rust = inv.iter().any(|x| x.rule == "rust");
            let mut why = if rust { "Rust 编译要用它。".to_string() } else { "编译 C++ 程序要用它。".to_string() };
            if k > 1 {
                why.push_str(&format!("电脑上装了 {k} 套生成工具，一般留一套就够；在 Visual Studio Installer 里能看到每套装了什么。"));
            }
            let advice = if rust && k == 1 { Advice::Keep } else { Advice::Check };
            ("微软的 C++ 编译工具。Rust 在 Windows 上编译要用它的链接器。".into(), (advice, why))
        }
        "winsdk" => (
            "编译 Windows 程序需要的系统头文件和库，一般和生成工具一起装。".into(),
            match newer(i, inv) {
                Some(nw) => (Advice::Check, format!("还有更新的 {}，旧版本一般用不到；有的项目会指定版本，删之前确认。", nw.name)),
                None => (Advice::Keep, "Rust 和 C++ 编译要用它。".into()),
            },
        ),
        "webview2" => ("很多软件用它显示界面，本程序也是。".into(), (Advice::Keep, "Windows 11 自带，删了本程序和很多软件都打不开。".into())),
        _ => (format!("{}，规则表里没有它。", kind_label(i.kind)), (Advice::Keep, "未识别，建议保持现状。".into())),
    };
    (desc, advice, why)
}

pub fn to_install(i: &Inst, used: Vec<EnvUsage>, default_for: Vec<String>, set_default_fix: Option<String>, inv: &[Inst]) -> EnvInstall {
    let (description, advice, advice_text) = describe(i, &used, &default_for, inv);
    EnvInstall {
        id: i.id.clone(),
        kind: i.kind,
        name: i.name.clone(),
        version: i.version.clone(),
        path: display_path(&i.path),
        source: i.source.clone(),
        bytes: i.bytes,
        count: i.count,
        default_for,
        description,
        advice,
        advice_text,
        used_by: used,
        uninstall: i.uninstall.as_ref().map(uninstall_info),
        set_default_fix,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envs::PyInfo;

    fn inst(id: &str, rule: &'static str, version: &str) -> Inst {
        Inst { id: id.into(), rule, version: Some(version.into()), name: id.into(), ..Default::default() }
    }

    #[test]
    fn advice_follows_facts() {
        let launcher = Inst { py: Some(PyInfo { launcher: true, ..Default::default() }), ..inst("pylauncher", "pylauncher", "3.11.9") };
        let manager = Inst { py: Some(PyInfo { manager: true, ..Default::default() }), ..inst("pymanager", "pymanager", "26.4") };
        // 有安装管理器时旧启动器可以删，没有时别删
        assert_eq!(describe(&launcher, &[], &[], &[launcher.clone(), manager.clone()]).1, Advice::Safe);
        assert_eq!(describe(&launcher, &[], &[], &[launcher.clone()]).1, Advice::Keep);

        let (s8, s9) = (inst("sdk8", "dotnet-sdk", "8.0.415"), inst("sdk9", "dotnet-sdk", "9.0.317"));
        let inv = [s8.clone(), s9.clone()];
        let (_, a, why) = describe(&s8, &[], &[], &inv);
        assert_eq!((a, why.as_str()), (Advice::Safe, "已经有更新的 9.0.317，没有项目指定要用 8.0.415（global.json）。"));
        let used = [EnvUsage { project_id: 3, via: "global.json：8.0.415".into() }];
        assert_eq!(describe(&s8, &used, &[], &inv).1, Advice::Keep);
        assert_eq!(describe(&s9, &[], &[], &inv).1, Advice::Check);

        let bt = |id: &str| inst(id, "buildtools", "17.14");
        let inv = [bt("a"), bt("b"), bt("c"), inst("rust", "rust", "1.99.1")];
        let (_, a, why) = describe(&inv[0], &[], &[], &inv);
        assert_eq!(a, Advice::Check);
        assert!(why.contains("装了 3 套生成工具"), "{why}");

        let unknown = inst("x", "whatever", "1.0");
        assert_eq!(describe(&unknown, &[], &[], &[]).2, "未识别，建议保持现状。");
    }

    #[test]
    fn bundled_copies_point_to_their_host() {
        let hermes = Inst { kind: Kind::Node, host: Some("hermes".into()), ..inst("found:22", "found", "22.23.2") };
        let (desc, a, why) = describe(&hermes, &[], &[], &[]);
        assert_eq!(desc, "hermes 这个程序自己带的一份 Node.js，给它内部用。");
        assert_eq!(a, Advice::Keep);
        assert_eq!(why, "是 hermes 的一部分，要删就卸载 hermes。它在 PATH 里排在后面，不影响你敲 node。");
    }

    #[test]
    fn uninstall_labels() {
        let r = Route::Uninstaller { command: "x".into(), machine: true, wow32: false, key: "k".into() };
        let u = uninstall_info(&r);
        assert_eq!((u.kind, u.label.as_str(), u.needs_admin), (UninstallKind::Uninstaller, "用系统卸载程序", true));
        assert!(!uninstall_info(&Route::Pymanager { tag: "3.14-64".into() }).needs_admin);
    }
}
