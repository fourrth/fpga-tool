//! Project loading and file discovery.
//!
//! The application layer owns filesystem discovery; `fpga_core` stays pure.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use fpga_core::{Board, Error as CoreError, Language, Manifest, SourceFile};

use crate::error::{Error, Result};

/// A discovered testbench.
#[derive(Debug, Clone)]
pub struct Test {
    /// Test name (filename stem).
    pub name: String,
    pub path: PathBuf,
    pub top: String,
    pub language: Language,
}

/// Generated artifact locations for one board.
#[derive(Debug, Clone)]
pub struct ArtifactPaths {
    pub target: PathBuf,
    pub tcl_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub tests_dir: PathBuf,
    pub generated_dir: PathBuf,
    pub synth_checkpoint: PathBuf,
    pub synth_report: PathBuf,
    pub routed_checkpoint: PathBuf,
    pub timing_report: PathBuf,
    pub utilization_report: PathBuf,
    pub bitstream: PathBuf,
}

impl ArtifactPaths {
    fn new(root: &Path, board: &Board) -> Self {
        let target = root.join("target").join(board.id);
        Self {
            tcl_dir: target.join("tcl"),
            logs_dir: target.join("logs"),
            tests_dir: target.join("tests"),
            generated_dir: target.join("generated"),
            synth_checkpoint: target.join("synth.dcp"),
            synth_report: target.join("synth_utilization.rpt"),
            routed_checkpoint: target.join("routed.dcp"),
            timing_report: target.join("timing.rpt"),
            utilization_report: target.join("utilization.rpt"),
            bitstream: target.join("bitstream.bit"),
            target,
        }
    }

    pub fn test_dir(&self, name: &str) -> PathBuf {
        self.tests_dir.join(name)
    }
}

/// A loaded v0.1 project.
#[derive(Debug, Clone)]
pub struct Project {
    pub root: PathBuf,
    pub manifest: Manifest,
    pub board: Board,
    pub sources: Vec<SourceFile>,
    pub tests: Vec<Test>,
    pub constraints: Vec<PathBuf>,
    pub include_dirs: Vec<PathBuf>,
    pub artifacts: ArtifactPaths,
}

impl Project {
    /// Find `fpga.toml` from `start` upwards and load the project.
    pub fn load(start: &Path) -> Result<Self> {
        let root = find_root(start)?;
        let manifest_text = fs::read_to_string(root.join("fpga.toml"))?;
        let manifest = Manifest::parse(&manifest_text)?;
        let board = Board::by_name(&manifest.project.board).ok_or_else(|| {
            CoreError::UnknownBoard(manifest.project.board.clone(), Board::supported_names())
        })?;

        let (sources, mut include_dirs) = discover_sources(&root.join("rtl"))?;
        if sources.is_empty() {
            return Err(Error::Usage(
                "no .v/.sv sources found under rtl/".to_string(),
            ));
        }
        include_dirs.push(root.join("rtl"));
        include_dirs.sort();
        include_dirs.dedup();

        let tests = discover_tests(&root.join("tb"))?;
        let constraints = discover_constraints(&root.join("constraints"))?;
        let artifacts = ArtifactPaths::new(&root, &board);

        Ok(Self {
            root,
            manifest,
            board,
            sources,
            tests,
            constraints,
            include_dirs,
            artifacts,
        })
    }

    /// Generate dev RTL into target/<board>/generated and add it to sources.
    pub fn sync_dev(&mut self) -> Result<Vec<PathBuf>> {
        let files = crate::devgen::sync(self)?;
        if files.is_empty() {
            return Ok(files);
        }
        for path in &files {
            if path.extension().and_then(|ext| ext.to_str()) == Some("sv") {
                self.sources.push(SourceFile {
                    path: path.clone(),
                    language: Language::SystemVerilog,
                });
            }
        }
        self.sources.sort_by(|a, b| a.path.cmp(&b.path));
        self.sources.dedup_by(|a, b| a.path == b.path);
        self.include_dirs.push(self.artifacts.generated_dir.clone());
        self.include_dirs.sort();
        self.include_dirs.dedup();
        Ok(files)
    }

    /// Create target/log/tcl/test directories.
    pub fn ensure_dirs(&self) -> Result<()> {
        fs::create_dir_all(&self.artifacts.target)?;
        fs::create_dir_all(&self.artifacts.logs_dir)?;
        fs::create_dir_all(&self.artifacts.tcl_dir)?;
        fs::create_dir_all(&self.artifacts.tests_dir)?;
        fs::create_dir_all(&self.artifacts.generated_dir)?;
        Ok(())
    }

    pub fn standard_for(&self, language: Language) -> String {
        self.manifest.languages.standard_for(language)
    }

    /// Standard used by a mixed/whole-project Verilator invocation.
    pub fn verilator_standard(&self) -> String {
        if self
            .sources
            .iter()
            .any(|source| source.language == Language::SystemVerilog)
        {
            self.standard_for(Language::SystemVerilog)
        } else {
            self.standard_for(Language::Verilog)
        }
    }

    pub fn find_test(&self, filter: Option<&str>) -> Result<Vec<&Test>> {
        match filter {
            None => Ok(self.tests.iter().collect()),
            Some(filter) => {
                let matches: Vec<&Test> = self
                    .tests
                    .iter()
                    .filter(|test| test.name == filter)
                    .collect();
                if matches.is_empty() {
                    return Err(Error::NoMatchingTest(filter.to_string()));
                }
                Ok(matches)
            }
        }
    }
}

/// Walk upwards from `start` until a directory containing `fpga.toml`.
pub fn find_root(start: &Path) -> Result<PathBuf> {
    let dir = if start.is_file() {
        start
            .parent()
            .map(Path::to_path_buf)
            .ok_or(Error::NotAProject)?
    } else {
        start.to_path_buf()
    };
    let mut dir = fpga_platform::absolute_path(&dir)?;
    loop {
        if dir.join("fpga.toml").is_file() {
            return Ok(dir);
        }
        if !dir.pop() {
            return Err(Error::NotAProject);
        }
    }
}

fn walk(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    if !dir.exists() {
        return Ok(files);
    }
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in fs::read_dir(&current)? {
            let path = entry?.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

fn discover_sources(rtl: &Path) -> Result<(Vec<SourceFile>, Vec<PathBuf>)> {
    if !rtl.is_dir() {
        return Err(Error::Usage(format!(
            "missing rtl/ directory at {}",
            rtl.display()
        )));
    }
    let mut sources = Vec::new();
    let mut include_dirs = BTreeSet::new();
    for path in walk(rtl)? {
        if Language::is_include(&path) {
            if let Some(parent) = path.parent() {
                include_dirs.insert(parent.to_path_buf());
            }
            continue;
        }
        let Some(language) = Language::from_path(&path) else {
            continue;
        };
        if language == Language::Vhdl {
            return Err(CoreError::VhdlUnsupported(path).into());
        }
        sources.push(SourceFile { path, language });
    }
    Ok((sources, include_dirs.into_iter().collect()))
}

fn discover_tests(tb: &Path) -> Result<Vec<Test>> {
    let mut tests = Vec::new();
    for path in walk(tb)? {
        let Some(language) = Language::from_path(&path) else {
            continue;
        };
        if language == Language::Vhdl {
            return Err(CoreError::VhdlUnsupported(path).into());
        }
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        if !stem.ends_with("_tb") {
            continue;
        }
        let name = stem.to_string();
        tests.push(Test {
            name: name.clone(),
            path,
            top: name,
            language,
        });
    }
    tests.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(tests)
}

fn discover_constraints(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for path in walk(dir)? {
        if path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("xdc"))
            .unwrap_or(false)
        {
            files.push(path);
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn discovers_sources_tests_and_constraints() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("fpga.toml"),
            &crate::templates::manifest("demo", "basys3", "top"),
        );
        write(&root.join("rtl/top.sv"), "module top; endmodule\n");
        write(&root.join("rtl/pkg/defs.svh"), "`define X 1\n");
        write(&root.join("tb/top_tb.sv"), "module top_tb; endmodule\n");
        write(&root.join("constraints/basys3.xdc"), "set_property\n");

        let project = Project::load(root).unwrap();
        assert_eq!(project.sources.len(), 1);
        assert_eq!(project.tests.len(), 1);
        assert_eq!(project.tests[0].name, "top_tb");
        assert_eq!(project.constraints.len(), 1);
        assert!(project.include_dirs.iter().any(|d| d.ends_with("pkg")));
    }

    #[test]
    fn rejects_vhdl_sources() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("fpga.toml"),
            &crate::templates::manifest("demo", "basys3", "top"),
        );
        write(&root.join("rtl/top.vhd"), "entity top is end;\n");
        let error = Project::load(root).unwrap_err();
        assert!(matches!(error, Error::Core(CoreError::VhdlUnsupported(_))));
    }

    #[test]
    fn error_when_not_a_project() {
        let dir = tempfile::tempdir().unwrap();
        let error = Project::load(dir.path()).unwrap_err();
        assert!(matches!(error, Error::NotAProject));
    }
}
