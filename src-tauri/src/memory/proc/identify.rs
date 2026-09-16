//! 从可执行文件路径与命令行提炼「这个进程到底在干什么」。
//! 纯函数，不做任何系统调用。

/// 进程的运行时类型。决定后续是否值得花 lsof 的代价去取 cwd。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runtime {
    Node,
    Java,
    Python,
    /// macOS 的 .app 包
    App,
    Other,
}

impl Runtime {
    /// cwd 只对脚本语言进程有意义（.app 的 cwd 通常是 `/`）
    pub fn needs_cwd(self) -> bool {
        matches!(self, Runtime::Node | Runtime::Java | Runtime::Python)
    }
}

/// 一个进程的语义身份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// 短名，如 "node" / "java" / "Visual Studio Code"
    pub name: String,
    /// 语义标签，如 "vite dev" / "EdtApplication"
    pub label: Option<String>,
    /// 附加提示，如 ["-Xmx4g", "local"]
    pub extra_hints: Vec<String>,
    pub runtime: Runtime,
}

pub fn identify(exe_path: &str, cmdline: &str) -> Identity {
    // 注意：ps 返回的是单个字符串，argv 边界已丢失。按空格切分对脚本语言
    // 足够用；含空格的 .app 路径改从 exe_path 取名。
    let args: Vec<&str> = cmdline.split_whitespace().collect();
    let exe_base = basename(exe_path);

    // 运行时判定必须先于 .app 兜底：homebrew/python.org 的 framework 布局、
    // IntelliJ 内嵌 JBR 等都会把可执行文件放进某个 .app 包里，若先命中 .app
    // 分支，node/java/python 各自的参数解析就永远执行不到。
    if is_node_exe(exe_base) {
        return identify_node(exe_base, &args);
    }
    if exe_base == "java" {
        return identify_java(&args);
    }
    if starts_with_ignore_ascii_case(exe_base, "python") {
        return identify_python(exe_path, exe_base, &args);
    }

    if let Some(app) = app_name_from_path(exe_path) {
        // Electron / Chromium 系的子进程带 --type=xxx，可以进一步映射成中文角色；
        // 没有 --type= 的（如 VSCode 的插件宿主）退而看命令行里跑的是哪个脚本。
        let label = chromium_role_label(&args).or_else(|| {
            args.iter()
                .skip(1)
                .find(|a| is_value(a) && is_js(a))
                .map(|s| strip_js_ext(basename(s)).to_string())
        });
        return Identity {
            name: shorten_app_name(app),
            label,
            extra_hints: Vec::new(),
            runtime: Runtime::App,
        };
    }

    Identity {
        name: exe_base.to_string(),
        label: None,
        extra_hints: Vec::new(),
        runtime: Runtime::Other,
    }
}

/// 把 Chromium 系子进程的 `--type=xxx` / `--utility-sub-type=X.mojom.Y` 映射成中文角色。
/// 没有 `--type=` 时返回 None，交给调用方去走脚本名退路。
fn chromium_role_label(args: &[&str]) -> Option<String> {
    // `--extension-process` 优先级最高：它同时也带 `--type=renderer`，
    // 但语义上是扩展进程，不能被 renderer 的判断截胡。
    if args.contains(&"--extension-process") {
        return Some("扩展进程".to_string());
    }

    let ty = args.iter().find_map(|a| a.strip_prefix("--type="))?;
    let label = match ty {
        "gpu-process" => "GPU 进程".to_string(),
        "renderer" => "渲染进程".to_string(),
        "utility" => match args.iter().find_map(|a| a.strip_prefix("--utility-sub-type=")) {
            Some("network.mojom.NetworkService") => "网络服务".to_string(),
            Some("storage.mojom.StorageService") => "存储服务".to_string(),
            Some("audio.mojom.AudioService") => "音频服务".to_string(),
            Some("video_capture.mojom.VideoCaptureService") => "视频采集服务".to_string(),
            // 未知的 sub-type：取 `X.mojom.Y` 的最后一段，别硬翻译
            Some(other) => other.rsplit('.').next().unwrap_or(other).to_string(),
            None => "工具进程".to_string(),
        },
        // 其他 --type=Z：保留原样
        other => other.to_string(),
    };
    Some(label)
}

/// 冗长的 .app 名简写。"Google Chrome for Testing Helper (Renderer)" 这类
/// Helper 名太长，角色信息 label 里已有，统一简写成 "Chrome for Testing"。
fn shorten_app_name(name: String) -> String {
    if name.starts_with("Google Chrome for Testing") {
        return "Chrome for Testing".to_string();
    }
    name
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// 从 `/Applications/Foo.app/Contents/MacOS/Foo` 这样的路径里取出最深一层的 `.app` 名
fn app_name_from_path(path: &str) -> Option<String> {
    path.split('/')
        .rfind(|seg| seg.ends_with(".app"))
        .map(|seg| seg.trim_end_matches(".app").to_string())
}

/// 判断一个参数是否是「非 flag」的实际值
fn is_value(arg: &str) -> bool {
    !arg.starts_with('-')
}

fn is_js(arg: &str) -> bool {
    arg.ends_with(".js") || arg.ends_with(".mjs") || arg.ends_with(".cjs")
}

/// `tsserver.js` -> `tsserver`
fn strip_js_ext(name: &str) -> &str {
    name.strip_suffix(".js")
        .or_else(|| name.strip_suffix(".mjs"))
        .or_else(|| name.strip_suffix(".cjs"))
        .unwrap_or(name)
}

/// 大小写不敏感的前缀匹配。framework 布局下 python 的可执行文件名是 `Python`（大写）。
fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

/// 只认 `node` 及 `node22` 这类带版本号的，不误伤 `nodemon`
fn is_node_exe(exe_base: &str) -> bool {
    match exe_base.strip_prefix("node") {
        Some(rest) => rest.chars().all(|c| c.is_ascii_digit()),
        None => false,
    }
}

fn identify_node(exe_base: &str, args: &[&str]) -> Identity {
    // 找第一个非 flag 的 js 脚本路径（跳过 argv[0] 自身）
    let script_idx = args
        .iter()
        .skip(1)
        .position(|a| is_value(a) && (is_js(a) || a.contains("/node_modules/.bin/")));

    let Some(rel) = script_idx else {
        return Identity {
            name: exe_base.to_string(),
            label: None,
            extra_hints: Vec::new(),
            runtime: Runtime::Node,
        };
    };
    let idx = rel + 1;
    let script = args[idx];

    let pkg = package_from_script(script);
    let main = pkg
        .clone()
        .unwrap_or_else(|| basename(script).to_string());

    // 拼上脚本之后的第一个非 flag 参数作为子命令
    let sub = args.get(idx + 1).filter(|a| is_value(a)).map(|s| s.to_string());
    // 没有真子命令时，若脚本文件名与包名末段不同（如 typescript 包下的
    // tsserver.js / typingsInstaller.js），把脚本名当子命令位显示出来，
    // 避免同一个包下用途完全不同的进程被压成同一个标签。
    let sub = sub.or_else(|| {
        let script_name = strip_js_ext(basename(script));
        let pkg_last = pkg.as_deref().map(|p| p.rsplit('/').next().unwrap_or(p));
        match pkg_last {
            Some(last) if last != script_name => Some(script_name.to_string()),
            _ => None,
        }
    });
    let label = match sub {
        Some(s) => format!("{main} {s}"),
        None => main,
    };

    Identity {
        name: exe_base.to_string(),
        label: Some(label),
        extra_hints: Vec::new(),
        runtime: Runtime::Node,
    }
}

/// 从脚本路径里提取 npm 包名：
/// - `.../node_modules/.bin/vite`         -> vite
/// - `.../node_modules/vite/bin/vite.js`  -> vite
/// - `.../node_modules/@nestjs/cli/...`   -> @nestjs/cli
fn package_from_script(script: &str) -> Option<String> {
    let segs: Vec<&str> = script.split('/').collect();
    let nm = segs.iter().rposition(|s| *s == "node_modules")?;

    let first = *segs.get(nm + 1)?;
    if first == ".bin" {
        return segs.get(nm + 2).map(|s| s.to_string());
    }
    if first.starts_with('@') {
        let second = segs.get(nm + 2)?;
        return Some(format!("{first}/{second}"));
    }
    Some(first.to_string())
}

fn identify_java(args: &[&str]) -> Identity {
    let mut extra_hints = Vec::new();
    for a in args {
        if a.starts_with("-Xmx") {
            extra_hints.push(a.to_string());
        }
        if let Some(profile) = a.strip_prefix("-Dspring.profiles.active=") {
            extra_hints.push(profile.to_string());
        }
    }

    // -jar 优先。像 Gradle wrapper 这种场景，jar 名本身（gradle-wrapper.jar）
    // 所有 Gradle 进程都一样，真正有用的信息是 jar 之后的第一个位置参数
    // （Gradle 任务名、Spring Boot 的子命令等），与 node 分支「包名 + 子命令」同构。
    let label = if let Some(pos) = args.iter().position(|a| *a == "-jar") {
        args.get(pos + 1).map(|jar| {
            let jar_name = basename(jar).to_string();
            let sub = args.get(pos + 2..).and_then(|rest| rest.iter().find(|a| is_value(a)));
            match sub {
                Some(s) => format!("{jar_name} {s}"),
                None => jar_name,
            }
        })
    } else {
        // 否则第一个非 flag 参数视为主类，取末段。
        // 跳过 argv[0]，并跳过紧跟在 -cp/-classpath 之后的路径值；
        // 找到就立即停止——主类之后的参数是传给它的位置参数，不能覆盖主类。
        let mut main_class: Option<String> = None;
        let mut skip_next = false;
        for a in args.iter().skip(1) {
            if skip_next {
                skip_next = false;
                continue;
            }
            if *a == "-cp" || *a == "-classpath" {
                skip_next = true;
                continue;
            }
            if is_value(a) {
                main_class = Some(a.rsplit('.').next().unwrap_or(a).to_string());
                break;
            }
        }
        main_class
    };

    Identity {
        name: "java".to_string(),
        label,
        extra_hints,
        runtime: Runtime::Java,
    }
}

fn identify_python(exe_path: &str, exe_base: &str, args: &[&str]) -> Identity {
    let mut extra_hints = Vec::new();
    if let Some(venv) = venv_owner(exe_path) {
        extra_hints.push(format!("venv:{venv}"));
    }

    // -m 模块优先
    let label = if let Some(pos) = args.iter().position(|a| *a == "-m") {
        args.get(pos + 1).map(|m| m.to_string())
    } else {
        args.iter()
            .skip(1)
            .find(|a| is_value(a) && a.ends_with(".py"))
            .map(|s| basename(s).to_string())
    };

    Identity {
        name: exe_base.to_string(),
        label,
        extra_hints,
        runtime: Runtime::Python,
    }
}

/// `/a/b/ml-pipeline/.venv/bin/python` -> `ml-pipeline`
fn venv_owner(exe_path: &str) -> Option<String> {
    let segs: Vec<&str> = exe_path.split('/').collect();
    let pos = segs.iter().position(|s| *s == ".venv" || *s == "venv")?;
    if pos == 0 || segs[pos - 1].is_empty() {
        return None;
    }
    Some(segs[pos - 1].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(exe: &str, cmd: &str) -> Identity {
        identify(exe, cmd)
    }

    #[test]
    fn node_识别_node_modules_bin_里的包名与子命令() {
        let r = id(
            "/Users/k/.volta/tools/image/node/22.14.0/bin/node",
            "node /Users/k/proj/web/node_modules/.bin/vite dev --host --port 3000",
        );
        assert_eq!(r.runtime, Runtime::Node);
        assert_eq!(r.name, "node");
        assert_eq!(r.label.as_deref(), Some("vite dev"));
    }

    #[test]
    fn node_识别_node_modules_包内路径() {
        let r = id(
            "/usr/local/bin/node",
            "node /Users/k/proj/web/node_modules/vite/bin/vite.js build",
        );
        assert_eq!(r.label.as_deref(), Some("vite build"));
    }

    #[test]
    fn node_保留_scoped_包名() {
        let r = id(
            "/usr/local/bin/node",
            "node /Users/k/proj/node_modules/@nestjs/cli/bin/nest.js start --watch",
        );
        assert_eq!(r.label.as_deref(), Some("@nestjs/cli start"));
    }

    #[test]
    fn node_普通脚本取文件名_并忽略随后的_flag() {
        let r = id("/usr/local/bin/node", "node /Users/k/proj/scripts/seed.js --force");
        // 只有非 flag 的参数才会被当作子命令拼进标签
        assert_eq!(r.label.as_deref(), Some("seed.js"));
    }

    #[test]
    fn node_包名与脚本名不同时同时显示两者() {
        let r = id(
            "/opt/homebrew/Cellar/node/22.14.0/bin/node",
            "node /opt/homebrew/lib/node_modules/typescript/lib/tsserver.js --serverMode partialSemantic --useInferredProjectPerProjectRoot",
        );
        assert_eq!(r.label.as_deref(), Some("typescript tsserver"));
    }

    #[test]
    fn node_包名与脚本名相同时不重复显示() {
        let r = id(
            "/Users/k/.volta/tools/image/node/22.14.0/bin/node",
            "node /Users/k/proj/web/node_modules/.bin/vite",
        );
        assert_eq!(r.label.as_deref(), Some("vite"));
    }

    #[test]
    fn nodemon_不被当成_node() {
        let r = id("/usr/local/bin/nodemon", "nodemon /a/b/server.js");
        assert_eq!(r.runtime, Runtime::Other);
        assert_eq!(r.name, "nodemon");
    }

    #[test]
    fn node_electron_子进程按_type_标注() {
        let r = id(
            "/Applications/Slack.app/Contents/Frameworks/Slack Helper (Renderer).app/Contents/MacOS/Slack Helper (Renderer)",
            "/Applications/Slack.app/Contents/Frameworks/Slack Helper (Renderer).app/Contents/MacOS/Slack Helper (Renderer) --type=renderer --lang=zh-CN",
        );
        assert_eq!(r.runtime, Runtime::App);
        assert_eq!(r.name, "Slack Helper (Renderer)");
        assert_eq!(r.label.as_deref(), Some("渲染进程"));
    }

    #[test]
    fn chrome_扩展进程优先于_renderer() {
        // 扩展进程同时带 --extension-process 和 --type=renderer，
        // 前者优先级更高，不能被判成普通渲染进程。
        let r = id(
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper",
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper --type=renderer --extension-process --lang=zh-CN",
        );
        assert_eq!(r.label.as_deref(), Some("扩展进程"));
    }

    #[test]
    fn chrome_for_testing_helper_简写为_chrome_for_testing() {
        // "Google Chrome for Testing Helper (Renderer)" 太长，角色信息 label 里已有，
        // 统一简写成 "Chrome for Testing"
        let base = "/Users/foo/Library/Caches/ms-playwright/chromium-1234/chrome-mac-arm64/Google Chrome for Testing.app/Contents/Frameworks/Google Chrome for Testing Framework.framework/Versions/151.0.7922.34/Helpers/Google Chrome for Testing Helper (Renderer).app/Contents/MacOS/Google Chrome for Testing Helper (Renderer)";
        let r = id(base, &format!("{base} --type=renderer --lang=en-US"));
        assert_eq!(r.name, "Chrome for Testing");
        assert_eq!(r.label.as_deref(), Some("渲染进程"));
    }

    #[test]
    fn chrome_for_testing_主进程也简写() {
        let base = "/Users/foo/Library/Caches/ms-playwright/chromium-1234/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing";
        let r = id(base, base);
        assert_eq!(r.name, "Chrome for Testing");
    }

    #[test]
    fn chrome_gpu进程() {
        let r = id(
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper (GPU).app/Contents/MacOS/Google Chrome Helper (GPU)",
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper (GPU).app/Contents/MacOS/Google Chrome Helper (GPU) --type=gpu-process --gpu-preferences=abc",
        );
        assert_eq!(r.label.as_deref(), Some("GPU 进程"));
    }

    #[test]
    fn chrome_utility_已知_sub_type_网络服务() {
        let r = id(
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper",
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper --type=utility --utility-sub-type=network.mojom.NetworkService --lang=zh-CN",
        );
        assert_eq!(r.label.as_deref(), Some("网络服务"));
    }

    #[test]
    fn chrome_utility_已知_sub_type_音频服务() {
        let r = id(
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper",
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper --type=utility --utility-sub-type=audio.mojom.AudioService",
        );
        assert_eq!(r.label.as_deref(), Some("音频服务"));
    }

    #[test]
    fn chrome_utility_未知_sub_type取末段() {
        let r = id(
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper",
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper --type=utility --utility-sub-type=foo.mojom.BarService",
        );
        assert_eq!(r.label.as_deref(), Some("BarService"));
    }

    #[test]
    fn chrome_utility_无_sub_type() {
        let r = id(
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper",
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper --type=utility --lang=zh-CN",
        );
        assert_eq!(r.label.as_deref(), Some("工具进程"));
    }

    #[test]
    fn vscode_插件宿主识别出_tsserver() {
        // .app 进程若没有 --type=，就退而从命令行里的脚本名判断它在跑什么
        let r = id(
            "/Applications/Visual Studio Code.app/Contents/Frameworks/Code Helper (Plugin).app/Contents/MacOS/Code Helper (Plugin)",
            "/Applications/Visual Studio Code.app/Contents/Frameworks/Code Helper (Plugin).app/Contents/MacOS/Code Helper (Plugin) /Applications/Visual Studio Code.app/Contents/Resources/app/extensions/node_modules/typescript/lib/tsserver.js --useInferredProjectPerProjectRoot",
        );
        assert_eq!(r.runtime, Runtime::App);
        assert_eq!(r.name, "Code Helper (Plugin)");
        assert_eq!(r.label.as_deref(), Some("tsserver"));
    }

    #[test]
    fn java_取_jar_文件名() {
        let r = id(
            "/Users/k/.sdkman/candidates/java/21.0.8-oracle/bin/java",
            "java -Xmx2g -jar /Users/k/proj/target/edt-backend-1.0.jar",
        );
        assert_eq!(r.runtime, Runtime::Java);
        assert_eq!(r.label.as_deref(), Some("edt-backend-1.0.jar"));
        assert!(r.extra_hints.contains(&"-Xmx2g".to_string()));
    }

    #[test]
    fn java_jar后的位置参数拼进标签() {
        // Gradle wrapper 进程的 label 光看 jar 名（所有 Gradle 进程都叫
        // gradle-wrapper.jar）等于什么都没说，真正有用的信息是它跑的任务。
        let r = id(
            "/Users/k/.sdkman/candidates/java/21.0.8-oracle/bin/java",
            "java -Xmx64m -Dorg.gradle.appname=gradlew -jar /Users/k/.gradle/wrapper/dists/xxx/gradle-wrapper.jar :edt-server:bootRun --spring.profiles.active=dev",
        );
        assert_eq!(
            r.label.as_deref(),
            Some("gradle-wrapper.jar :edt-server:bootRun")
        );
    }

    #[test]
    fn java_主类不被后续位置参数顶掉() {
        // com.foo.Tool 是主类，input.txt 是传给它的位置参数，
        // 不能被后者覆盖成 "txt"
        let r = id(
            "/Users/k/.sdkman/candidates/java/21.0.8-oracle/bin/java",
            "java -cp /a/b com.foo.Tool input.txt",
        );
        assert_eq!(r.label.as_deref(), Some("Tool"));
    }

    #[test]
    fn java_取主类末段并带出_spring_profile() {
        let r = id(
            "/Users/k/.sdkman/candidates/java/21.0.8-oracle/bin/java",
            "java -Xmx4g -Dspring.profiles.active=local -cp /a/b/classes com.essex.edt.EdtApplication",
        );
        assert_eq!(r.label.as_deref(), Some("EdtApplication"));
        assert!(r.extra_hints.contains(&"-Xmx4g".to_string()));
        assert!(r.extra_hints.contains(&"local".to_string()));
    }

    #[test]
    fn python_取脚本文件名() {
        let r = id("/usr/bin/python3", "python3 /Users/k/proj/train.py --epochs 10");
        assert_eq!(r.runtime, Runtime::Python);
        assert_eq!(r.label.as_deref(), Some("train.py"));
    }

    #[test]
    fn python_取_m_模块名() {
        let r = id("/usr/bin/python3", "python3 -m http.server 8000");
        assert_eq!(r.label.as_deref(), Some("http.server"));
    }

    #[test]
    fn python_framework布局也能识别() {
        // homebrew / python.org 官方包 / --enable-framework 的 pyenv 都是这种布局，
        // 可执行文件名是大写的 `Python`，且路径本身经过 `.app` 包；
        // 必须先命中 python 判定，不能被 .app 兜底截胡。
        let r = id(
            "/opt/homebrew/Cellar/python@3.14/3.14.6/Frameworks/Python.framework/Versions/3.14/Resources/Python.app/Contents/MacOS/Python",
            "/opt/homebrew/Cellar/python@3.14/3.14.6/Frameworks/Python.framework/Versions/3.14/Resources/Python.app/Contents/MacOS/Python -m http.server 8000",
        );
        assert_eq!(r.runtime, Runtime::Python);
        assert_eq!(r.label.as_deref(), Some("http.server"));
    }

    #[test]
    fn python_framework布局跑脚本() {
        let r = id(
            "/opt/homebrew/Cellar/python@3.14/3.14.6/Frameworks/Python.framework/Versions/3.14/Resources/Python.app/Contents/MacOS/Python",
            "/opt/homebrew/Cellar/python@3.14/3.14.6/Frameworks/Python.framework/Versions/3.14/Resources/Python.app/Contents/MacOS/Python /Users/k/proj/train.py --epochs 10",
        );
        assert_eq!(r.runtime, Runtime::Python);
        assert_eq!(r.label.as_deref(), Some("train.py"));
    }

    #[test]
    fn intellij内嵌_jbr_的_java_不被_app_截胡() {
        // IntelliJ IDEA.app 内嵌的 JBR 启动 java 时，可执行文件路径也经过 .app 包，
        // 同样要求 java 判定先于 .app 兜底。
        let r = id(
            "/Applications/IntelliJ IDEA.app/Contents/jbr/Contents/Home/bin/java",
            "java -Xmx2g -jar /Users/k/proj/target/edt-backend-1.0.jar",
        );
        assert_eq!(r.runtime, Runtime::Java);
        assert_eq!(r.label.as_deref(), Some("edt-backend-1.0.jar"));
    }

    #[test]
    fn python_venv在根目录时不产出空标签() {
        // segs 是 ["", "venv", "bin", "python"]，venv 前面没有目录名，
        // 不能把空字符串当成 owner 塞进 extra_hints
        let r = id("/venv/bin/python", "/venv/bin/python /a/run.py");
        assert!(!r.extra_hints.iter().any(|h| h == "venv:"));
    }

    #[test]
    fn python_标出_venv_所属目录() {
        let r = id(
            "/Users/k/proj/ml-pipeline/.venv/bin/python",
            "/Users/k/proj/ml-pipeline/.venv/bin/python /Users/k/proj/ml-pipeline/run.py",
        );
        assert_eq!(r.label.as_deref(), Some("run.py"));
        assert!(r.extra_hints.contains(&"venv:ml-pipeline".to_string()));
    }

    #[test]
    fn app_从_exe_路径取应用名而非切分命令行() {
        // 命令行含空格会被切碎，所以 .app 名称必须从 exe_path 取
        let r = id(
            "/Applications/Microsoft Teams.app/Contents/MacOS/MSTeams",
            "/Applications/Microsoft Teams.app/Contents/MacOS/MSTeams",
        );
        assert_eq!(r.runtime, Runtime::App);
        assert_eq!(r.name, "Microsoft Teams");
    }

    #[test]
    fn 兜底用可执行文件短名() {
        let r = id("/usr/sbin/cupsd", "/usr/sbin/cupsd -l");
        assert_eq!(r.runtime, Runtime::Other);
        assert_eq!(r.name, "cupsd");
        assert_eq!(r.label, None);
    }

    #[test]
    fn 空命令行不_panic() {
        let r = id("/usr/bin/foo", "");
        assert_eq!(r.name, "foo");
    }
}
