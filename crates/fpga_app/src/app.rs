//! Application use cases.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use fpga_core::{Board, Diagnostic, Language, SourceFile, Timing, BASYS3};

use crate::error::{Error, Result};
use crate::project::{find_root, Project, Test};
use crate::services::{
    BitstreamRequest, ImplRequest, LintReport, LintRequest, ProgramReport, ProgramRequest,
    Services, StageReport, SynthRequest, TestReport, TestRequest, ToolInfo,
};
use crate::templates;

/// Result of `fpga check`.
#[derive(Debug, Clone)]
pub struct CheckReport {
    pub diagnostics: Vec<Diagnostic>,
    pub log_path: Option<PathBuf>,
}

impl CheckReport {
    pub fn errors(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diag| diag.severity == fpga_core::Severity::Error)
            .count()
    }

    pub fn warnings(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diag| diag.severity == fpga_core::Severity::Warning)
            .count()
    }
}

/// Result of `fpga test`.
#[derive(Debug, Clone)]
pub struct TestSummary {
    pub reports: Vec<TestReport>,
}

impl TestSummary {
    pub fn passed(&self) -> usize {
        self.reports.iter().filter(|report| report.passed).count()
    }

    pub fn failed(&self) -> usize {
        self.reports.len() - self.passed()
    }

    pub fn all_passed(&self) -> bool {
        self.failed() == 0
    }
}

/// Result of `fpga build`.
#[derive(Debug, Clone)]
pub struct BuildReport {
    pub check: CheckReport,
    pub synth: StageReport,
    pub implementation: StageReport,
    pub bitstream: StageReport,
}

/// Result of `fpga run`.
#[derive(Debug, Clone)]
pub struct RunReport {
    pub build: BuildReport,
    pub program: ProgramReport,
}

/// Tool status shown by `fpga doctor`.
#[derive(Debug, Clone)]
pub struct ToolStatus {
    pub info: ToolInfo,
    pub required: bool,
}

/// Result of `fpga doctor`.
#[derive(Debug, Clone)]
pub struct DoctorReport {
    pub board: Board,
    pub project_loaded: bool,
    pub tools: Vec<ToolStatus>,
    pub board_detect: std::result::Result<String, String>,
}

/// Result of `fpga new` / `fpga init`.
#[derive(Debug, Clone)]
pub struct CreatedProject {
    pub root: PathBuf,
    pub sources: usize,
    pub tests: usize,
    pub constraints: usize,
}

/// The application object: use cases over injected capabilities.
pub struct App {
    services: Services,
}

impl App {
    pub fn new(services: Services) -> Self {
        Self { services }
    }

    /// Create a project from the embedded blink template.
    pub fn new_project(
        &self,
        cwd: &Path,
        name: &str,
        board_id: &str,
        vcs: Option<&str>,
    ) -> Result<CreatedProject> {
        validate_project_name(name)?;
        validate_vcs(vcs)?;
        let board = Board::by_name(board_id).ok_or_else(|| {
            fpga_core::Error::UnknownBoard(board_id.to_string(), Board::supported_names())
        })?;
        let root = cwd.join(name);
        if root.exists() {
            return Err(Error::AlreadyExists(root));
        }
        fs::create_dir_all(root.join("rtl"))?;
        fs::create_dir_all(root.join("tb"))?;
        fs::create_dir_all(root.join("constraints"))?;
        fs::write(
            root.join("fpga.toml"),
            templates::manifest(name, board.id, "top"),
        )?;
        fs::write(root.join("rtl/top.sv"), templates::TOP_SV)?;
        fs::write(root.join("tb/top_tb.sv"), templates::TOP_TB_SV)?;
        fs::write(root.join("constraints/basys3.xdc"), templates::BASYS3_XDC)?;
        fs::write(root.join("README.md"), templates::readme(name))?;
        write_gitignore(&root, vcs, true)?;

        Ok(CreatedProject {
            root,
            sources: 1,
            tests: 1,
            constraints: 1,
        })
    }

    /// Create a serial-command project from the embedded dev template.
    pub fn new_dev_project(
        &self,
        cwd: &Path,
        name: &str,
        board_id: &str,
        vcs: Option<&str>,
    ) -> Result<CreatedProject> {
        validate_project_name(name)?;
        validate_vcs(vcs)?;
        let board = Board::by_name(board_id).ok_or_else(|| {
            fpga_core::Error::UnknownBoard(board_id.to_string(), Board::supported_names())
        })?;
        if board.uart.is_none() {
            return Err(Error::Dev(format!(
                "board '{}' has no UART metadata for a dev project",
                board.id
            )));
        }
        let root = cwd.join(name);
        if root.exists() {
            return Err(Error::AlreadyExists(root));
        }
        fs::create_dir_all(root.join("rtl/dev"))?;
        fs::create_dir_all(root.join("tb"))?;
        fs::create_dir_all(root.join("constraints"))?;
        fs::write(
            root.join("fpga.toml"),
            templates::dev_manifest(name, board.id),
        )?;
        fs::write(root.join("rtl/dev_top.sv"), templates::DEV_TOP_SV)?;
        fs::write(root.join("rtl/dev/cmd_echo.sv"), templates::DEV_CMD_ECHO_SV)?;
        fs::write(
            root.join("rtl/dev/cmd_sumsq.sv"),
            templates::DEV_CMD_SUMSQ_SV,
        )?;
        fs::write(root.join("rtl/dev/cmd_dot.sv"), templates::DEV_CMD_DOT_SV)?;
        fs::write(root.join("tb/dev_top_tb.sv"), templates::DEV_TOP_TB_SV)?;
        fs::write(
            root.join("constraints/basys3.xdc"),
            templates::DEV_BASYS3_XDC,
        )?;
        fs::write(root.join("README.md"), templates::dev_readme(name))?;
        write_gitignore(&root, vcs, true)?;

        let mut project = Project::load(&root)?;
        project.sync_dev()?;
        Ok(CreatedProject {
            root,
            sources: 4,
            tests: 1,
            constraints: 1,
        })
    }

    /// Adopt an existing folder that already has `rtl/`.
    pub fn init_project(
        &self,
        cwd: &Path,
        board_id: &str,
        top: &str,
        vcs: Option<&str>,
    ) -> Result<CreatedProject> {
        if cwd.join("fpga.toml").exists() {
            return Err(Error::AlreadyExists(cwd.join("fpga.toml")));
        }
        if !cwd.join("rtl").is_dir() {
            return Err(Error::Usage(format!(
                "cannot init: {} has no rtl/ directory",
                cwd.display()
            )));
        }
        if top.trim().is_empty() {
            return Err(Error::Usage("--top must not be empty".to_string()));
        }
        let board = Board::by_name(board_id).ok_or_else(|| {
            fpga_core::Error::UnknownBoard(board_id.to_string(), Board::supported_names())
        })?;

        let name = cwd
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("project");
        let manifest_path = cwd.join("fpga.toml");
        fs::write(&manifest_path, templates::manifest(name, board.id, top))?;

        write_gitignore(cwd, vcs, false)?;

        match Project::load(cwd) {
            Ok(project) => Ok(CreatedProject {
                root: project.root,
                sources: project.sources.len(),
                tests: project.tests.len(),
                constraints: project.constraints.len(),
            }),
            Err(error) => {
                let _ = fs::remove_file(&manifest_path);
                Err(error)
            }
        }
    }

    /// Lint all RTL.
    pub fn check(&self, cwd: &Path) -> Result<CheckReport> {
        let mut project = Project::load(cwd)?;
        project.sync_dev()?;
        self.check_project(&project)
    }

    fn check_project(&self, project: &Project) -> Result<CheckReport> {
        project.ensure_dirs()?;
        let request = LintRequest {
            sources: project.sources.clone(),
            includes: project.include_dirs.clone(),
            cwd: project.root.clone(),
            standard: project.verilator_standard(),
            log_path: project.artifacts.logs_dir.join("check.log"),
            work_dir: project.artifacts.target.join("lint"),
        };
        let LintReport {
            diagnostics,
            log_path,
            ..
        } = self.services.linter.lint(&request)?;
        Ok(CheckReport {
            diagnostics,
            log_path,
        })
    }

    /// Run all (or one filtered) testbench.
    pub fn test(&self, cwd: &Path, filter: Option<&str>, wave: bool) -> Result<TestSummary> {
        let mut project = Project::load(cwd)?;
        project.sync_dev()?;
        if project.tests.is_empty() {
            return Err(Error::NoTests(
                project.root.join("tb").display().to_string(),
            ));
        }
        let tests = project.find_test(filter)?;
        project.ensure_dirs()?;

        let mut reports = Vec::new();
        for test in tests {
            let work_dir = project.artifacts.test_dir(&test.name);
            fs::create_dir_all(&work_dir)?;
            let standard = test_standard(&project, test);
            let request = TestRequest {
                sources: project.sources.clone(),
                includes: project.include_dirs.clone(),
                testbench: SourceFile {
                    path: test.path.clone(),
                    language: test.language,
                },
                tb_top: test.top.clone(),
                work_dir: work_dir.clone(),
                cwd: project.root.clone(),
                wave,
                standard,
            };
            match self.services.simulator.run(&request) {
                Ok(report) => reports.push(report),
                Err(error) => reports.push(TestReport {
                    name: test.name.clone(),
                    passed: false,
                    duration: Duration::ZERO,
                    output: format!("{error}"),
                    log_path: None,
                    wave_path: None,
                }),
            }
        }
        Ok(TestSummary { reports })
    }

    /// Synthesis only.
    pub fn synth(&self, cwd: &Path) -> Result<StageReport> {
        let mut project = Project::load(cwd)?;
        project.sync_dev()?;
        self.synth_project(&project)
    }

    fn synth_project(&self, project: &Project) -> Result<StageReport> {
        project.ensure_dirs()?;
        let request = SynthRequest {
            sources: project.sources.clone(),
            constraints: project.constraints.clone(),
            includes: project.include_dirs.clone(),
            top: project.manifest.project.top.clone(),
            part: project.board.part.to_string(),
            work_dir: project.artifacts.target.clone(),
            tcl_path: project.artifacts.tcl_dir.join("synth.tcl"),
            log_path: project.artifacts.logs_dir.join("synth.log"),
            checkpoint_path: project.artifacts.synth_checkpoint.clone(),
            report_path: project.artifacts.synth_report.clone(),
        };
        self.services.synthesizer.synth(&request)
    }

    /// Place and route only.
    pub fn implementation(&self, cwd: &Path, allow_timing_fail: bool) -> Result<StageReport> {
        let mut project = Project::load(cwd)?;
        project.sync_dev()?;
        self.implementation_project(&project, allow_timing_fail)
    }

    fn implementation_project(
        &self,
        project: &Project,
        allow_timing_fail: bool,
    ) -> Result<StageReport> {
        project.ensure_dirs()?;
        if !project.artifacts.synth_checkpoint.exists() {
            return Err(Error::MissingPrerequisite(
                project.artifacts.synth_checkpoint.display().to_string(),
                "fpga synth",
            ));
        }
        let request = ImplRequest {
            synth_checkpoint: project.artifacts.synth_checkpoint.clone(),
            routed_checkpoint: project.artifacts.routed_checkpoint.clone(),
            timing_report: project.artifacts.timing_report.clone(),
            utilization_report: project.artifacts.utilization_report.clone(),
            work_dir: project.artifacts.target.clone(),
            tcl_path: project.artifacts.tcl_dir.join("impl.tcl"),
            log_path: project.artifacts.logs_dir.join("impl.log"),
        };
        let report = self.services.place_router.place_route(&request)?;
        check_timing(report.timing, allow_timing_fail)?;
        Ok(report)
    }

    /// Bitstream only.
    pub fn bitstream(&self, cwd: &Path, allow_timing_fail: bool) -> Result<StageReport> {
        let mut project = Project::load(cwd)?;
        project.sync_dev()?;
        self.bitstream_project(&project, allow_timing_fail)
    }

    fn bitstream_project(&self, project: &Project, allow_timing_fail: bool) -> Result<StageReport> {
        project.ensure_dirs()?;
        if !project.artifacts.routed_checkpoint.exists() {
            return Err(Error::MissingPrerequisite(
                project.artifacts.routed_checkpoint.display().to_string(),
                "fpga impl",
            ));
        }
        let request = BitstreamRequest {
            routed_checkpoint: project.artifacts.routed_checkpoint.clone(),
            bitstream_path: project.artifacts.bitstream.clone(),
            timing_report: project.artifacts.timing_report.clone(),
            work_dir: project.artifacts.target.clone(),
            tcl_path: project.artifacts.tcl_dir.join("bitstream.tcl"),
            log_path: project.artifacts.logs_dir.join("bitstream.log"),
        };
        let report = self.services.bitstream_writer.bitstream(&request)?;
        if let Err(error) = check_timing(report.timing, allow_timing_fail) {
            let _ = fs::remove_file(&project.artifacts.bitstream);
            return Err(error);
        }
        Ok(report)
    }

    /// Full pipeline: check -> synth -> impl -> bitstream.
    pub fn build(&self, cwd: &Path, allow_timing_fail: bool) -> Result<BuildReport> {
        let mut project = Project::load(cwd)?;
        project.sync_dev()?;
        project.ensure_dirs()?;

        let check = self.check_project(&project)?;
        if check.errors() > 0 {
            return Err(Error::LintFailedWith(check.diagnostics.clone()));
        }

        let synth = self.synth_project(&project)?;
        let implementation = self.implementation_project(&project, allow_timing_fail)?;
        let bitstream = self.bitstream_project(&project, allow_timing_fail)?;
        Ok(BuildReport {
            check,
            synth,
            implementation,
            bitstream,
        })
    }

    /// Program the bitstream, building it first when it is missing.
    pub fn program(&self, cwd: &Path) -> Result<ProgramReport> {
        let mut project = Project::load(cwd)?;
        project.sync_dev()?;
        let built = if !project.artifacts.bitstream.exists() {
            self.build(cwd, false)?;
            project = Project::load(cwd)?;
            project.sync_dev()?;
            true
        } else {
            false
        };
        let mut report = self.program_project(&project)?;
        if built {
            let mut chars = report.message.chars();
            if let Some(first) = chars.next() {
                report.message =
                    format!("built and {}{}", first.to_ascii_lowercase(), chars.as_str());
            }
        }
        Ok(report)
    }

    fn program_project(&self, project: &Project) -> Result<ProgramReport> {
        if !project.artifacts.bitstream.exists() {
            return Err(Error::MissingPrerequisite(
                project.artifacts.bitstream.display().to_string(),
                "fpga build",
            ));
        }
        let request = ProgramRequest {
            bitstream: project.artifacts.bitstream.clone(),
            board_id: project.board.id.to_string(),
            programmer_board: project.board.programmer_board.to_string(),
            log_path: project.artifacts.logs_dir.join("program.log"),
        };
        self.services.programmer.program(&request)
    }

    /// Build then program.
    pub fn run(&self, cwd: &Path, allow_timing_fail: bool) -> Result<RunReport> {
        let build = self.build(cwd, allow_timing_fail)?;
        let project = Project::load(cwd)?;
        let program = self.program_project(&project)?;
        Ok(RunReport { build, program })
    }

    /// Regenerate dev RTL under target/<board>/generated.
    pub fn sync_dev(&self, cwd: &Path) -> Result<Vec<std::path::PathBuf>> {
        let mut project = Project::load(cwd)?;
        project.sync_dev()
    }

    /// Register a new dev command and regenerate its RTL.
    pub fn new_dev_command(
        &self,
        cwd: &Path,
        name: &str,
        request: &[String],
        response: &[String],
        opcode: Option<u8>,
    ) -> Result<crate::dev::NewCommandReport> {
        crate::dev::new_command(cwd, name, request, response, opcode)
    }

    /// List serial ports.
    pub fn dev_ports(&self, cwd: &Path) -> Result<Vec<crate::services::SerialPortInfo>> {
        let project = Project::load(cwd)?;
        crate::dev::ports(&project, self.services.serial.as_deref())
    }

    /// List registered dev commands.
    pub fn dev_commands(&self, cwd: &Path) -> Result<Vec<String>> {
        let project = Project::load(cwd)?;
        crate::dev::command_list(&project)
    }

    /// Run one registered dev command.
    pub fn dev_invoke(
        &self,
        cwd: &Path,
        command: &str,
        args: &[String],
        port: Option<&str>,
        baud: Option<u32>,
    ) -> Result<crate::dev::DevReport> {
        let project = Project::load(cwd)?;
        crate::dev::invoke(
            &project,
            self.services.serial.as_deref(),
            command,
            args,
            port,
            baud,
        )
    }

    /// Inspect tools and board.
    pub fn doctor(&self, cwd: &Path) -> Result<DoctorReport> {
        let (board, project_loaded) = match Project::load(cwd) {
            Ok(project) => (project.board, true),
            Err(Error::NotAProject) => (BASYS3, false),
            Err(error) => return Err(error),
        };

        let mut tools: Vec<ToolStatus> = Vec::new();
        for info in [
            self.services.linter.probe(),
            self.services.simulator.probe(),
            self.services.synthesizer.probe(),
            self.services.place_router.probe(),
            self.services.bitstream_writer.probe(),
            self.services.programmer.probe(),
        ] {
            if !tools.iter().any(|tool| tool.info.name == info.name) {
                tools.push(ToolStatus {
                    info,
                    required: true,
                });
            }
        }
        let board_detect = self
            .services
            .programmer
            .detect(&board)
            .map_err(|error| error.to_string());

        Ok(DoctorReport {
            board,
            project_loaded,
            tools,
            board_detect,
        })
    }

    /// Remove generated artifacts.
    pub fn clean(&self, cwd: &Path) -> Result<()> {
        let root = find_root(cwd)?;
        let target = root.join("target");
        if target.exists() {
            fs::remove_dir_all(target)?;
        }
        Ok(())
    }
}

fn validate_vcs(vcs: Option<&str>) -> Result<()> {
    match vcs {
        None | Some("none") | Some("git") => Ok(()),
        Some(other) => Err(Error::Usage(format!(
            "unsupported vcs '{other}'; supported: git, none"
        ))),
    }
}

fn write_gitignore(root: &Path, vcs: Option<&str>, overwrite: bool) -> Result<()> {
    let Some(vcs) = vcs else {
        return Ok(());
    };
    if vcs == "none" {
        return Ok(());
    }
    if vcs != "git" {
        return Err(Error::Usage(format!(
            "unsupported vcs '{vcs}'; supported: git, none"
        )));
    }
    let path = root.join(".gitignore");
    if path.exists() && !overwrite {
        return Ok(());
    }
    fs::write(path, templates::GITIGNORE)?;
    Ok(())
}

fn validate_project_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || !name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        return Err(Error::Usage(format!(
            "invalid project name '{name}': use letters, digits, '_' or '-'"
        )));
    }
    Ok(())
}

fn test_standard(project: &Project, test: &Test) -> String {
    if test.language == Language::SystemVerilog
        || project
            .sources
            .iter()
            .any(|source| source.language == Language::SystemVerilog)
    {
        project.standard_for(Language::SystemVerilog)
    } else {
        project.standard_for(Language::Verilog)
    }
}

fn check_timing(timing: Option<Timing>, allow_timing_fail: bool) -> Result<()> {
    match timing {
        Some(timing) if !timing.passed() && !allow_timing_fail => Err(Error::TimingFailure {
            wns_ns: timing.wns_ns,
        }),
        Some(_) => Ok(()),
        None => Err(Error::TimingUnavailable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{
        BitstreamRequest, BitstreamWriter, ImplRequest, LintReport, LintRequest, Linter,
        PlaceRouter, ProgramRequest, Programmer, Simulator, StageReport, SynthRequest, Synthesizer,
        TestReport, TestRequest, ToolInfo,
    };
    use std::sync::{Arc, Mutex};

    type Calls = Arc<Mutex<Vec<&'static str>>>;

    struct FakeLinter {
        calls: Calls,
        errors: usize,
    }

    impl Linter for FakeLinter {
        fn probe(&self) -> ToolInfo {
            ToolInfo::available("fake-lint", Some("1".to_string()))
        }

        fn lint(&self, request: &LintRequest) -> Result<LintReport> {
            self.calls.lock().unwrap().push("check");
            Ok(LintReport {
                diagnostics: (0..self.errors)
                    .map(|index| Diagnostic::error(format!("error {index}")))
                    .collect(),
                output: String::new(),
                log_path: Some(request.log_path.clone()),
            })
        }
    }

    struct FakeSynth {
        calls: Calls,
    }

    impl Synthesizer for FakeSynth {
        fn probe(&self) -> ToolInfo {
            ToolInfo::available("fake-synth", Some("1".to_string()))
        }

        fn synth(&self, request: &SynthRequest) -> Result<StageReport> {
            self.calls.lock().unwrap().push("synth");
            std::fs::write(&request.checkpoint_path, b"dcp")?;
            Ok(StageReport::empty())
        }
    }

    struct FakeImpl {
        calls: Calls,
        timing: Option<Timing>,
    }

    impl PlaceRouter for FakeImpl {
        fn probe(&self) -> ToolInfo {
            ToolInfo::available("fake-impl", Some("1".to_string()))
        }

        fn place_route(&self, request: &ImplRequest) -> Result<StageReport> {
            self.calls.lock().unwrap().push("impl");
            std::fs::write(&request.routed_checkpoint, b"dcp")?;
            let mut report = StageReport::empty();
            report.timing = self.timing;
            Ok(report)
        }
    }

    struct FakeBitstream {
        calls: Calls,
        timing: Option<Timing>,
    }

    impl BitstreamWriter for FakeBitstream {
        fn probe(&self) -> ToolInfo {
            ToolInfo::available("fake-bitstream", Some("1".to_string()))
        }

        fn bitstream(&self, request: &BitstreamRequest) -> Result<StageReport> {
            self.calls.lock().unwrap().push("bitstream");
            std::fs::write(&request.bitstream_path, b"bit")?;
            let mut report = StageReport::empty();
            report.timing = self.timing;
            Ok(report)
        }
    }

    struct FakeSimulator;

    impl Simulator for FakeSimulator {
        fn probe(&self) -> ToolInfo {
            ToolInfo::available("fake-sim", Some("1".to_string()))
        }

        fn run(&self, request: &TestRequest) -> Result<TestReport> {
            Ok(TestReport {
                name: request.tb_top.clone(),
                passed: true,
                duration: Duration::ZERO,
                output: String::new(),
                log_path: None,
                wave_path: None,
            })
        }
    }

    struct FakeProgrammer;

    impl Programmer for FakeProgrammer {
        fn probe(&self) -> ToolInfo {
            ToolInfo::available("fake-programmer", Some("1".to_string()))
        }

        fn program(&self, request: &ProgramRequest) -> Result<ProgramReport> {
            Ok(ProgramReport {
                message: format!("programmed {}", request.board_id),
                output: String::new(),
                log_path: None,
            })
        }

        fn detect(&self, _board: &Board) -> Result<String> {
            Ok("fake board".to_string())
        }
    }

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("rtl")).unwrap();
        std::fs::create_dir_all(root.join("tb")).unwrap();
        std::fs::create_dir_all(root.join("constraints")).unwrap();
        std::fs::write(
            root.join("fpga.toml"),
            crate::templates::manifest("demo", "basys3", "top"),
        )
        .unwrap();
        std::fs::write(root.join("rtl/top.sv"), "module top; endmodule\n").unwrap();
        std::fs::write(root.join("tb/top_tb.sv"), "module top_tb; endmodule\n").unwrap();
        std::fs::write(root.join("constraints/basys3.xdc"), "").unwrap();
        dir
    }

    fn app(calls: Calls, lint_errors: usize, timing: Option<Timing>) -> App {
        App::new(Services {
            linter: Box::new(FakeLinter {
                calls: calls.clone(),
                errors: lint_errors,
            }),
            simulator: Box::new(FakeSimulator),
            synthesizer: Box::new(FakeSynth {
                calls: calls.clone(),
            }),
            place_router: Box::new(FakeImpl {
                calls: calls.clone(),
                timing,
            }),
            bitstream_writer: Box::new(FakeBitstream { calls, timing }),
            programmer: Box::new(FakeProgrammer),
            serial: None,
        })
    }

    #[test]
    fn build_runs_stages_in_order() {
        let dir = project();
        let calls = Calls::default();
        let app = app(calls.clone(), 0, Some(Timing { wns_ns: 1.0 }));
        app.build(dir.path(), false).unwrap();
        assert_eq!(
            &*calls.lock().unwrap(),
            &["check", "synth", "impl", "bitstream"]
        );
    }

    #[test]
    fn build_stops_on_lint_errors() {
        let dir = project();
        let calls = Calls::default();
        let app = app(calls.clone(), 1, Some(Timing { wns_ns: 1.0 }));
        let error = app.build(dir.path(), false).unwrap_err();
        assert!(matches!(error, Error::LintFailedWith(_)));
        assert_eq!(&*calls.lock().unwrap(), &["check"]);
    }

    #[test]
    fn build_stops_before_bitstream_on_timing_failure() {
        let dir = project();
        let calls = Calls::default();
        let app = app(calls.clone(), 0, Some(Timing { wns_ns: -1.0 }));
        let error = app.build(dir.path(), false).unwrap_err();
        assert!(matches!(error, Error::TimingFailure { .. }));
        assert_eq!(&*calls.lock().unwrap(), &["check", "synth", "impl"]);
        assert!(!dir.path().join("target/basys3/bitstream.bit").exists());
    }

    #[test]
    fn program_builds_a_missing_bitstream() {
        let dir = project();
        let calls = Calls::default();
        let app = app(calls.clone(), 0, Some(Timing { wns_ns: 1.0 }));
        let report = app.program(dir.path()).unwrap();
        assert_eq!(
            &*calls.lock().unwrap(),
            &["check", "synth", "impl", "bitstream"]
        );
        assert!(report.message.contains("built and programmed"));
    }

    #[test]
    fn build_allows_timing_failure_with_flag() {
        let dir = project();
        let calls = Calls::default();
        let app = app(calls.clone(), 0, Some(Timing { wns_ns: -1.0 }));
        app.build(dir.path(), true).unwrap();
        assert_eq!(
            &*calls.lock().unwrap(),
            &["check", "synth", "impl", "bitstream"]
        );
        assert!(dir.path().join("target/basys3/bitstream.bit").exists());
    }
}
