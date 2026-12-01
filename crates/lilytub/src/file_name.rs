//! File names split into directory, base name and extension
//! (flower/file-name.cc).

const DIRSEP: char = '/';

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileName {
    pub root: String,
    pub dir: String,
    pub base: String,
    pub ext: String,
    pub is_absolute: bool,
}

/// Backslashes to slashes: on Windows the two are interchangeable.
fn slashify(file_name: &str) -> String {
    file_name.replace('\\', "/").replace("//", "/")
}

/// The directory part of a file name; empty if there is none.
pub fn dir_name(file_name: &str) -> String {
    let mut s = slashify(file_name);
    if s.ends_with('/') {
        s.pop();
    }
    match s.rfind('/') {
        Some(i) => s[..i].to_owned(),
        None => String::new(),
    }
}

pub fn get_working_directory() -> String {
    std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()
}

impl FileName {
    pub fn new(file_name: &str) -> FileName {
        // On Windows a drive (`c:`) is the root; `c:foo` is not absolute.
        #[cfg(windows)]
        let slashified = slashify(file_name);
        #[cfg(windows)]
        let (root, file_name) = match slashified.split_once(':') {
            Some((root, rest)) => (root.to_owned(), rest),
            None => (String::new(), slashified.as_str()),
        };
        #[cfg(not(windows))]
        let root = String::new();
        let mut name = FileName { root, is_absolute: file_name.starts_with(DIRSEP), ..FileName::default() };
        let mut rest = file_name;
        if let Some(i) = rest.rfind(DIRSEP) {
            name.dir = rest[..i].to_owned();
            rest = &rest[i + 1..];
        }
        // `.' and `..' are directories.
        if rest == "." || rest == ".." {
            if !name.dir.is_empty() {
                name.dir.push(DIRSEP);
            }
            name.dir.push_str(rest);
            return name;
        }
        match rest.rfind('.') {
            Some(i) => {
                name.base = rest[..i].to_owned();
                name.ext = rest[i + 1..].to_owned();
            }
            None => name.base = rest.to_owned(),
        }
        name
    }

    pub fn dir_part(&self) -> String {
        let mut s = String::new();
        if !self.root.is_empty() {
            s.push_str(&self.root);
            s.push(':');
        }
        // The special case of `/'.
        if self.dir.is_empty() && self.is_absolute {
            s.push(DIRSEP);
        }
        s.push_str(&self.dir);
        s
    }

    pub fn file_part(&self) -> String {
        if self.ext.is_empty() { self.base.clone() } else { format!("{}.{}", self.base, self.ext) }
    }

    pub fn absolute(&self, cwd: &str) -> FileName {
        if self.is_absolute {
            return self.clone();
        }
        let cwd_name = FileName::new(&format!("{cwd}/file.ext"));
        let mut dir = cwd_name.dir;
        if !self.dir.is_empty() {
            dir.push('/');
            dir.push_str(&self.dir);
        }
        FileName { root: cwd_name.root, dir, base: self.base.clone(), ext: self.ext.clone(), is_absolute: true }
    }

    /// Removes `.` and resolves `..` components of the directory.
    pub fn canonicalized(&self) -> FileName {
        let mut c = self.clone();
        let dir = c.dir.replace("//", "/");
        let mut new_components: Vec<&str> = Vec::new();
        for (i, component) in dir.split('/').enumerate() {
            if i > 0 && component == "." {
                continue;
            } else if !new_components.is_empty() && component == ".." {
                let s = new_components.pop().unwrap();
                if new_components.is_empty() {
                    new_components.push(if s == "." { ".." } else { "." });
                }
            } else {
                new_components.push(component);
            }
        }
        c.dir = new_components.join("/");
        c
    }
}

impl std::fmt::Display for FileName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let d = self.dir_part();
        let file = self.file_part();
        if !file.is_empty() && !self.dir.is_empty() { write!(f, "{d}{DIRSEP}{file}") } else { write!(f, "{d}{file}") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitting() {
        let f = FileName::new("/usr/share/foo.tar.gz");
        assert_eq!((f.dir.as_str(), f.base.as_str(), f.ext.as_str(), f.is_absolute), ("/usr/share", "foo.tar", "gz", true));
        assert_eq!(f.to_string(), "/usr/share/foo.tar.gz");
        assert_eq!(FileName::new("/foo").to_string(), "/foo");
        assert_eq!(FileName::new("a/b/").to_string(), "a/b");
        assert_eq!(FileName::new("..").dir, "..");
        assert_eq!(FileName::new("a/..").dir, "a/..");
        assert_eq!(FileName::new("score").file_part(), "score");
        assert_eq!(dir_name("a/b/c.ly"), "a/b");
        assert_eq!(dir_name("c.ly"), "");
    }

    #[test]
    fn canonical() {
        assert_eq!(FileName::new("/a/./b/../c/x.ly").canonicalized().to_string(), "/a/c/x.ly");
        assert_eq!(FileName::new("a/../x.ly").canonicalized().to_string(), "./x.ly");
        assert_eq!(FileName::new("b/x").absolute("/cwd").to_string(), "/cwd/b/x");
    }

    /// As in flower/test-file-name.cc.
    #[test]
    fn drives() {
        if cfg!(windows) {
            assert_eq!(FileName::new("c:/abc/def.g").absolute("/home").to_string(), "c:/abc/def.g");
            assert_eq!(FileName::new("c:abc/def.g").absolute("c:/home").to_string(), "c:/home/abc/def.g");
            assert_eq!(FileName::new("d:abc/def.g").absolute("c:/home").to_string(), "c:/home/abc/def.g");
            assert_eq!(FileName::new(r"D:\a\b\score.ly").to_string(), "D:/a/b/score.ly");
            assert_eq!(FileName::new(r"D:\a\b\score.ly").base, "score");
        } else {
            assert_eq!(FileName::new("c:/abc/def.g").absolute("/home").to_string(), "/home/c:/abc/def.g");
        }
    }
}
