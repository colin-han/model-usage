//! 从进程工作目录推断它属于哪个项目。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// 缓存有效期。进程生命周期内项目名不会变，60 秒足够。
const CACHE_TTL: Duration = Duration::from_secs(60);

/// 向上查找的最大层数
const MAX_DEPTH: usize = 5;

/// 缓存条目数上限。超过后清理其中已过期的条目，避免这个监控工具
/// 自己在长期运行中把 cwd 缓存越攒越大，造成内存泄漏。
const MAX_CACHE_ENTRIES: usize = 512;

pub struct ProjectResolver {
    cache: HashMap<PathBuf, (Option<String>, Instant)>,
}

impl Default for ProjectResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl ProjectResolver {
    pub fn new() -> Self {
        Self {
            cache: HashMap::new(),
        }
    }

    /// 从 cwd 向上最多 MAX_DEPTH 层查找项目根并取名。缓存 key 是传入的 cwd 本身。
    pub fn resolve(&mut self, cwd: &Path) -> Option<String> {
        if let Some((cached, at)) = self.cache.get(cwd) {
            if at.elapsed() < CACHE_TTL {
                return cached.clone();
            }
        }

        if self.cache.len() >= MAX_CACHE_ENTRIES {
            evict_expired(&mut self.cache);
        }

        let result = lookup(cwd);
        self.cache
            .insert(cwd.to_path_buf(), (result.clone(), Instant::now()));
        result
    }
}

/// 清理缓存里已过期的条目。抽成独立函数便于测试——
/// 用一个足够老的 Instant 灌入缓存即可验证，不用真的等 60 秒。
fn evict_expired(cache: &mut HashMap<PathBuf, (Option<String>, Instant)>) {
    cache.retain(|_, (_, at)| at.elapsed() < CACHE_TTL);
}

/// 逐层向上探测，首个命中即返回
fn lookup(cwd: &Path) -> Option<String> {
    let mut dir = cwd;
    for _ in 0..MAX_DEPTH {
        if let Some(name) = name_from_dir(dir) {
            return Some(name);
        }
        dir = dir.parent()?;
    }
    None
}

/// 在单个目录里按优先级探测各种项目文件
fn name_from_dir(dir: &Path) -> Option<String> {
    let dir_name = || {
        dir.file_name()
            .and_then(|s| s.to_str())
            .map(str::to_string)
    };

    // 读取失败（如权限问题）时一律退回目录名，而不是让整个函数提前返回
    // None——那样会跳过同目录的 `.git` 兜底，直接跳去上一级目录。
    if dir.join("package.json").is_file() {
        return std::fs::read_to_string(dir.join("package.json"))
            .ok()
            .and_then(|text| json_name(&text))
            .or_else(dir_name);
    }
    if dir.join("pyproject.toml").is_file() {
        return std::fs::read_to_string(dir.join("pyproject.toml"))
            .ok()
            .and_then(|text| toml_name(&text))
            .or_else(dir_name);
    }
    if dir.join("pom.xml").is_file() {
        return std::fs::read_to_string(dir.join("pom.xml"))
            .ok()
            .and_then(|text| xml_tag(&text, "artifactId"))
            .or_else(dir_name);
    }
    if dir.join("Cargo.toml").is_file() {
        return std::fs::read_to_string(dir.join("Cargo.toml"))
            .ok()
            .and_then(|text| toml_name(&text))
            .or_else(dir_name);
    }
    if dir.join("go.mod").is_file() {
        return std::fs::read_to_string(dir.join("go.mod"))
            .ok()
            .and_then(|text| go_module_name(&text))
            .or_else(dir_name);
    }
    if dir.join(".git").exists() {
        return dir_name();
    }
    None
}

/// 从 package.json 取 name。用 serde_json 而非手写解析。
fn json_name(text: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    v.get("name")?.as_str().map(str::to_string)
}

/// 从 TOML 里找第一个 `name = "xxx"`。
/// 不引入 toml crate——Cargo.toml 与 pyproject.toml 的 name 都在文件靠前位置，
/// 逐行扫描足够，且省一个依赖。
fn toml_name(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("name") else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let value = rest.trim().trim_matches('"').trim_matches('\'');
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

/// 取 XML 里第一个 <tag>值</tag>
fn xml_tag(text: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    let value = text[start..end].trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

/// `module github.com/foo/bar-svc` -> `bar-svc`
fn go_module_name(text: &str) -> Option<String> {
    let line = text.lines().find(|l| l.trim_start().starts_with("module "))?;
    let path = line.trim().strip_prefix("module ")?.trim();
    path.rsplit('/').next().map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn write(dir: &Path, name: &str, content: &str) {
        fs::write(dir.join(name), content).expect("写入测试文件");
    }

    #[test]
    fn 读取_package_json_的_name_字段() {
        let tmp = TempDir::new().expect("临时目录");
        write(tmp.path(), "package.json", r#"{"name": "edt-web", "version": "1.0.0"}"#);

        let mut r = ProjectResolver::new();
        assert_eq!(r.resolve(tmp.path()).as_deref(), Some("edt-web"));
    }

    #[test]
    fn package_json_无_name_时退回目录名() {
        let tmp = TempDir::new().expect("临时目录");
        let proj = tmp.path().join("my-proj");
        fs::create_dir(&proj).expect("建目录");
        write(&proj, "package.json", r#"{"version": "1.0.0"}"#);

        let mut r = ProjectResolver::new();
        assert_eq!(r.resolve(&proj).as_deref(), Some("my-proj"));
    }

    #[cfg(unix)]
    #[test]
    fn package_json_读取失败时退回目录名而非直接放弃() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = TempDir::new().expect("临时目录");
        let proj = tmp.path().join("no-read-proj");
        fs::create_dir(&proj).expect("建目录");
        write(&proj, "package.json", r#"{"name": "should-not-be-read"}"#);
        // 去掉读权限，模拟 IO 失败；同目录没有别的兜底文件，
        // 必须退回目录名而不是让 name_from_dir 整体提前返回 None
        fs::set_permissions(proj.join("package.json"), fs::Permissions::from_mode(0o000))
            .expect("设置权限");

        let mut r = ProjectResolver::new();
        let result = r.resolve(&proj);

        // 恢复权限，避免 TempDir 清理时因权限不足失败
        fs::set_permissions(proj.join("package.json"), fs::Permissions::from_mode(0o644))
            .expect("恢复权限");

        assert_eq!(result.as_deref(), Some("no-read-proj"));
    }

    #[test]
    fn package_json_内容损坏时退回目录名() {
        let tmp = TempDir::new().expect("临时目录");
        let proj = tmp.path().join("broken-proj");
        fs::create_dir(&proj).expect("建目录");
        write(&proj, "package.json", "{ 这不是 json");

        let mut r = ProjectResolver::new();
        assert_eq!(r.resolve(&proj).as_deref(), Some("broken-proj"));
    }

    #[test]
    fn 从子目录向上找到项目根() {
        let tmp = TempDir::new().expect("临时目录");
        write(tmp.path(), "package.json", r#"{"name": "root-pkg"}"#);
        let deep = tmp.path().join("src/components/widgets");
        fs::create_dir_all(&deep).expect("建目录");

        let mut r = ProjectResolver::new();
        assert_eq!(r.resolve(&deep).as_deref(), Some("root-pkg"));
    }

    #[test]
    fn 超过最大深度就放弃() {
        let tmp = TempDir::new().expect("临时目录");
        write(tmp.path(), "package.json", r#"{"name": "too-far"}"#);
        let deep = tmp.path().join("a/b/c/d/e/f/g");
        fs::create_dir_all(&deep).expect("建目录");

        let mut r = ProjectResolver::new();
        assert_eq!(r.resolve(&deep), None);
    }

    #[test]
    fn 读取_pyproject_toml() {
        let tmp = TempDir::new().expect("临时目录");
        write(
            tmp.path(),
            "pyproject.toml",
            "[project]\nname = \"ml-pipeline\"\nversion = \"0.1\"\n",
        );

        let mut r = ProjectResolver::new();
        assert_eq!(r.resolve(tmp.path()).as_deref(), Some("ml-pipeline"));
    }

    #[test]
    #[allow(non_snake_case)] // 函数名里的 artifactId 对应 pom.xml 字段名，保持一致更易读
    fn 读取_pom_xml_的_artifactId() {
        let tmp = TempDir::new().expect("临时目录");
        write(
            tmp.path(),
            "pom.xml",
            r#"<project><groupId>com.essex</groupId><artifactId>edt-backend</artifactId></project>"#,
        );

        let mut r = ProjectResolver::new();
        assert_eq!(r.resolve(tmp.path()).as_deref(), Some("edt-backend"));
    }

    #[test]
    fn 读取_cargo_toml() {
        let tmp = TempDir::new().expect("临时目录");
        write(tmp.path(), "Cargo.toml", "[package]\nname = \"my-crate\"\n");

        let mut r = ProjectResolver::new();
        assert_eq!(r.resolve(tmp.path()).as_deref(), Some("my-crate"));
    }

    #[test]
    fn 读取_go_mod_取末段() {
        let tmp = TempDir::new().expect("临时目录");
        write(tmp.path(), "go.mod", "module github.com/foo/bar-svc\n\ngo 1.22\n");

        let mut r = ProjectResolver::new();
        assert_eq!(r.resolve(tmp.path()).as_deref(), Some("bar-svc"));
    }

    #[test]
    fn 只有_git_目录时用目录名() {
        let tmp = TempDir::new().expect("临时目录");
        let proj = tmp.path().join("plain-repo");
        fs::create_dir(&proj).expect("建目录");
        fs::create_dir(proj.join(".git")).expect("建 .git");

        let mut r = ProjectResolver::new();
        assert_eq!(r.resolve(&proj).as_deref(), Some("plain-repo"));
    }

    #[test]
    fn 什么都没有返回_none() {
        let tmp = TempDir::new().expect("临时目录");
        let mut r = ProjectResolver::new();
        assert_eq!(r.resolve(tmp.path()), None);
    }

    #[test]
    fn 缓存超过上限时清理过期条目() {
        let mut r = ProjectResolver::new();
        // 灌入 MAX_CACHE_ENTRIES 条已经过期（远超 CACHE_TTL）的条目
        let expired_at = Instant::now() - CACHE_TTL - Duration::from_secs(1);
        for i in 0..MAX_CACHE_ENTRIES {
            r.cache
                .insert(PathBuf::from(format!("/fake/{i}")), (None, expired_at));
        }
        assert_eq!(r.cache.len(), MAX_CACHE_ENTRIES);

        let tmp = TempDir::new().expect("临时目录");
        r.resolve(tmp.path());

        // 过期条目应被清理掉，缓存不会无限增长
        assert!(r.cache.len() < MAX_CACHE_ENTRIES);
    }

    #[test]
    fn 第二次解析命中缓存_删掉文件也仍返回旧值() {
        let tmp = TempDir::new().expect("临时目录");
        write(tmp.path(), "package.json", r#"{"name": "cached"}"#);

        let mut r = ProjectResolver::new();
        assert_eq!(r.resolve(tmp.path()).as_deref(), Some("cached"));

        fs::remove_file(tmp.path().join("package.json")).expect("删文件");
        // 缓存未过期，仍应返回旧值
        assert_eq!(r.resolve(tmp.path()).as_deref(), Some("cached"));
    }
}
