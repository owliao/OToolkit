pub mod adb;
pub mod error;
pub mod models;
pub mod project;
pub mod validation;

use openidea_plugin::details::ProcessLog;
use openidea_plugin::host::{self, Command};
use openidea_plugin::views::{Body, Button, TreeItem, View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    Context, Error, Event, Invocation, NotificationLevel, PickItem, Plugin, PluginRunConfiguration,
    RunConfigurations, register_plugin,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const VIEW_DEVICES: &str = "android.devices";
const VIEW_LOGCAT: &str = "android.logcat";
const RUN_DETECTOR_GRADLE_ID: &str = "android-gradle";
const RUN_CONFIG_M0_ID: &str = "android-m0-debug";
const STORAGE_ACTIVE_DEVICE: &str = "android.active_device";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SpikeDevice {
    serial: String,
    state: String,
    model: Option<String>,
}

#[derive(Debug, Clone)]
struct PendingDeploy {
    run_id: String,
    serial: String,
    apk_path: String,
    component: String,
}

#[derive(Default)]
pub struct AndroidOToolkit {
    initialized: bool,
    devices: Vec<SpikeDevice>,
    active_serial: Option<String>,
    last_error: Option<String>,
    last_status: String,
    // Keyed by module path (":app") so stale run_ids are ignored on re-trigger.
    pending_deploys: HashMap<String, PendingDeploy>,
}

impl AndroidOToolkit {
    fn ensure_loaded(&mut self) {
        if self.initialized {
            return;
        }
        self.initialized = true;
        if let Ok(Some(saved)) = host::storage::get(STORAGE_ACTIVE_DEVICE)
            && !saved.trim().is_empty()
        {
            self.active_serial = Some(saved);
        }
    }

    fn refresh_devices(&mut self) -> Result<String, Error> {
        self.ensure_loaded();
        let cmd = Command::new("adb").args(["devices", "-l"]);
        let out = match host::run_command(&cmd, None, None) {
            Ok(out) => out,
            Err(err) => {
                let msg = format!("adb devices -l failed: {err:?}");
                self.last_error = Some(msg.clone());
                self.last_status = "ADB error".into();
                host::refresh_view(VIEW_DEVICES);
                return Err(err);
            }
        };

        if out.status != Some(0) {
            let msg = format!(
                "adb exited with {:?}: {}",
                out.status,
                out.stderr.trim()
            );
            self.last_error = Some(msg.clone());
            self.last_status = "ADB error".into();
            host::refresh_view(VIEW_DEVICES);
            return Err(Error::Failed(msg));
        }

        self.devices = parse_devices_minimal(&out.stdout);
        self.last_error = None;

        // Auto-select single online device when active serial is absent/offline.
        let online: Vec<&SpikeDevice> = self.devices.iter().filter(|d| d.state == "device").collect();
        let active_online = self
            .active_serial
            .as_deref()
            .is_some_and(|s| online.iter().any(|d| d.serial == s));
        if !active_online {
            self.active_serial = online.first().map(|d| d.serial.clone());
            if let Some(serial) = &self.active_serial {
                let _ = host::storage::set(STORAGE_ACTIVE_DEVICE, serial);
            }
        }

        let summary = format!(
            "Found {} device(s) ({} online)",
            self.devices.len(),
            online.len()
        );
        self.last_status = summary.clone();
        host::refresh_view(VIEW_DEVICES);
        Ok(summary)
    }

    fn resolve_device_serial(&mut self) -> Result<String, Error> {
        if self.devices.is_empty() {
            let _ = self.refresh_devices()?;
        }
        if let Some(serial) = self.active_serial.clone()
            && self
                .devices
                .iter()
                .any(|d| d.serial == serial && d.state == "device")
        {
            return Ok(serial);
        }
        if let Some(first) = self.devices.iter().find(|d| d.state == "device") {
            let serial = first.serial.clone();
            self.active_serial = Some(serial.clone());
            let _ = host::storage::set(STORAGE_ACTIVE_DEVICE, &serial);
            return Ok(serial);
        }
        Err(Error::Failed(
            "No online Android device found. Boot AVD or connect USB device, then Refresh.".into(),
        ))
    }

    fn start_m0_gradle_run(&mut self, ctx: &Invocation) -> Result<String, Error> {
        self.ensure_loaded();
        let serial = self.resolve_device_serial()?;
        let project = ctx.project().or_else(host::invoking_project).ok_or_else(|| {
            Error::Failed("Open an Android Gradle project (e.g. .m0-android-sample) first.".into())
        })?;
        let root = project.root()?;
        let has_settings = project.read_file("settings.gradle.kts").is_ok()
            || project.read_file("settings.gradle").is_ok();
        let apk_path = format!(
            "{}/app/build/outputs/apk/debug/app-debug.apk",
            root.trim_end_matches('/')
        );

        let run_id = host::start_run(
            RUN_DETECTOR_GRADLE_ID,
            &[":app:assembleDebug".into()],
            false,
        )
        .map_err(|err| {
            Error::Failed(format!(
                "start_run('{RUN_DETECTOR_GRADLE_ID}') failed in root='{root}' (has_settings={has_settings}): {err:?}"
            ))
        })?;
        self.pending_deploys.insert(
            ":app".into(),
            PendingDeploy {
                run_id: run_id.clone(),
                serial: serial.clone(),
                apk_path,
                component: "com.owliao.m0sample.debug/com.owliao.m0sample.MainActivity".into(),
            },
        );

        let msg = format!("Started Gradle build (run_id={run_id}) for device {serial}");
        self.last_status = msg.clone();
        host::refresh_view(VIEW_DEVICES);
        Ok(msg)
    }

    fn start_m0_gradle_terminal(&mut self, ctx: &Invocation) -> Result<String, Error> {
        self.ensure_loaded();
        let serial = self.resolve_device_serial()?;
        let project = ctx.project().or_else(host::invoking_project).ok_or_else(|| {
            Error::Failed("Open an Android Gradle project (e.g. m0-android-sample) first.".into())
        })?;
        let root = project.root()?;
        let apk_path = format!(
            "{}/app/build/outputs/apk/debug/app-debug.apk",
            root.trim_end_matches('/')
        );

        let cmd = Command::new("gradle").arg(":app:assembleDebug");
        let op_id = host::open_terminal_session("m0-gradle-build", "Gradle · :app:assembleDebug", &cmd)?;
        self.pending_deploys.insert(
            ":app".into(),
            PendingDeploy {
                run_id: op_id.clone(),
                serial: serial.clone(),
                apk_path,
                component: "com.owliao.m0sample.debug/com.owliao.m0sample.MainActivity".into(),
            },
        );

        let msg = format!("Started Gradle Terminal Session (id={op_id}) for device {serial}");
        self.last_status = msg.clone();
        host::refresh_view(VIEW_DEVICES);
        Ok(msg)
    }

    fn open_process_logcat(&mut self) -> Result<String, Error> {
        self.ensure_loaded();
        let serial = self.resolve_device_serial()?;
        let log = ProcessLog::new(
            "adb",
            &["-s", &serial, "logcat", "-v", "threadtime", "-T", "200"],
        )
            .toggle("errors", "Errors Only (*:E)", &["*:E"])
            .toggle("crash", "Crash Buffer", &["-b", "crash"]);
        host::open_log_tab(
            &format!("android-logcat-{serial}"),
            &format!("Logcat · {serial}"),
            &log,
        )?;
        Ok(format!("Opened ProcessLog Logcat for {serial}"))
    }

    fn open_webview_logcat(&mut self) -> Result<String, Error> {
        self.ensure_loaded();
        let serial = self.resolve_device_serial()?;
        host::reveal_view(VIEW_LOGCAT)?;
        let payload = serde_json::json!({
            "type": "context",
            "serial": serial,
            "args": ["-s", serial, "logcat", "-v", "threadtime", "-T", "100"],
        })
        .to_string();
        let _ = host::post_view_message(VIEW_LOGCAT, &payload);
        Ok(format!("Revealed WebView Logcat for {serial}"))
    }

    fn launch_emulator(&mut self) -> Result<String, Error> {
        self.ensure_loaded();
        let cmd = Command::new("emulator").arg("-list-avds");
        let out = host::run_command(&cmd, None, None).map_err(|err| {
            Error::Failed(format!(
                "Cannot run emulator (confirm process:emulator executable in Settings › Plugins): {err:?}"
            ))
        })?;
        if out.status != Some(0) {
            return Err(Error::Failed(format!(
                "emulator -list-avds failed: {}",
                out.stderr.trim()
            )));
        }
        let avds: Vec<String> = out
            .stdout
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        if avds.is_empty() {
            return Err(Error::Failed("No Android AVDs found.".into()));
        }
        let chosen = if avds.len() == 1 {
            avds[0].clone()
        } else {
            let items: Vec<PickItem> = avds
                .iter()
                .map(|name| PickItem {
                    key: name.clone(),
                    label: name.clone(),
                    description: Some("Android Virtual Device".into()),
                })
                .collect();
            match host::pick("Select Android Emulator (AVD)", &items)? {
                Some(name) => name,
                None => return Err(Error::Cancelled),
            }
        };
        host::open_terminal(
            &format!("Emulator · {chosen}"),
            "emulator",
            &["-avd".into(), chosen.clone()],
        )?;
        self.last_status = format!("Launched AVD: {chosen}");
        host::refresh_view(VIEW_DEVICES);
        Ok(format!("Launched AVD {chosen} in Terminal tab"))
    }

    fn run_chained_install(&mut self, deploy: PendingDeploy) {
        // M0 S-03: wrap >30MB APK install + am start inside begin_task (60s budget).
        let task = host::begin_task("Android OToolkit: Installing APK & Launching...", true);
        task.report(10, Some(100), Some("Installing APK via adb install -r -t..."));

        let install_cmd = Command::new("adb").args([
            "-s",
            &deploy.serial,
            "install",
            "-r",
            "-t",
            &deploy.apk_path,
        ]);

        match host::run_command(&install_cmd, None, None) {
            Ok(out) if out.status == Some(0) => {
                task.report(80, Some(100), Some("Launching MainActivity..."));
                let start_cmd = Command::new("adb").args([
                    "-s",
                    &deploy.serial,
                    "shell",
                    "am",
                    "start",
                    "-n",
                    &deploy.component,
                ]);
                match host::run_command(&start_cmd, None, None) {
                    Ok(start_out) if start_out.status == Some(0) => {
                        task.report(100, Some(100), Some("Launched"));
                        self.last_status = format!("Installed & launched on {}", deploy.serial);
                        host::notify(
                            NotificationLevel::Info,
                            "Android OToolkit (S-03 PASS)",
                            &format!(
                                "Installed {} and launched {} on {}",
                                deploy.apk_path, deploy.component, deploy.serial
                            ),
                        );
                    }
                    Ok(start_out) => {
                        host::notify(
                            NotificationLevel::Error,
                            "Android OToolkit: Launch Failed",
                            &format!(
                                "am start exited {:?}: {} {}",
                                start_out.status,
                                start_out.stdout.trim(),
                                start_out.stderr.trim()
                            ),
                        );
                    }
                    Err(err) => {
                        host::notify(
                            NotificationLevel::Error,
                            "Android OToolkit: Launch Error",
                            &format!("{err:?}"),
                        );
                    }
                }
            }
            Ok(out) => {
                host::notify(
                    NotificationLevel::Error,
                    "Android OToolkit: APK Install Failed",
                    &format!(
                        "adb install exited {:?}: {} {}",
                        out.status,
                        out.stdout.trim(),
                        out.stderr.trim()
                    ),
                );
            }
            Err(err) => {
                host::notify(
                    NotificationLevel::Error,
                    "Android OToolkit: APK Install Error",
                    &format!("{err:?}"),
                );
            }
        }
        drop(task);
        host::refresh_view(VIEW_DEVICES);
    }
}

impl Plugin for AndroidOToolkit {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        self.ensure_loaded();
        Ok(())
    }

    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        _arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match id {
            "devices.refresh" => self.refresh_devices().map(Some),
            "spike.gradle-run" => self.start_m0_gradle_run(ctx).map(Some),
            "device.logcat" => self.open_process_logcat().map(Some),
            "device.logcat-web" => self.open_webview_logcat().map(Some),
            "emulator.launch" => self.launch_emulator().map(Some),
            _ => Err(Error::NotFound(format!("Unknown command: {id}"))),
        }
    }

    fn handle_events(&mut self, events: &[Event], _ctx: &Invocation) {
        self.ensure_loaded();
        for event in events {
            let completion = if let Some(exited) = event.run_exited() {
                Some((exited.id, exited.status, exited.killed))
            } else if let Some(term) = event.terminal_exited() {
                Some((term.id, term.status, term.closed))
            } else {
                None
            };

            if let Some((op_id, status, aborted)) = completion {
                let matched_module = self
                    .pending_deploys
                    .iter()
                    .find(|(_, d)| d.run_id == op_id)
                    .map(|(k, _)| k.clone());

                let Some(module_key) = matched_module else {
                    continue;
                };
                let Some(deploy) = self.pending_deploys.remove(&module_key) else {
                    continue;
                };

                if aborted || status != Some(0) {
                    self.last_status = format!(
                        "Gradle build failed/cancelled (status={status:?}, aborted={aborted})"
                    );
                    host::notify(
                        NotificationLevel::Warning,
                        "Android OToolkit: Build Stopped",
                        &self.last_status,
                    );
                    host::refresh_view(VIEW_DEVICES);
                    continue;
                }

                self.run_chained_install(deploy);
            }
        }
    }
}

impl Views for AndroidOToolkit {
    /// Strictly pure in-memory render (< 5ms); never executes external CLIs.
    fn render(
        &mut self,
        view: &str,
        _viewport: Option<Viewport>,
        _ctx: &Invocation,
    ) -> Result<View, Error> {
        if view != VIEW_DEVICES {
            return Ok(View::message("Android OToolkit"));
        }

        let mut items = Vec::new();
        if let Some(err) = &self.last_error {
            items.push(
                TreeItem::new("section:env_warning", "ADB Error — Click Refresh to retry")
                    .detail(err),
            );
        }

        let devices_label = format!("Devices ({})", self.devices.len());
        items.push(TreeItem::new("section:devices", &devices_label).expandable(true));

        if self.devices.is_empty() {
            items.push(
                TreeItem::new("hint:no_devices", "Click Refresh to scan ADB devices")
                    .parent("section:devices"),
            );
        } else {
            for dev in &self.devices {
                let is_active = self.active_serial.as_deref() == Some(dev.serial.as_str());
                let prefix = if is_active { "[Active] " } else { "" };
                let label = match &dev.model {
                    Some(model) => format!("{prefix}{model} ({})", dev.serial),
                    None => format!("{prefix}{}", dev.serial),
                };
                items.push(
                    TreeItem::new(&format!("dev:{}", dev.serial), &label)
                        .parent("section:devices")
                        .detail(&dev.state),
                );
            }
        }

        items.push(TreeItem::new("section:spike", "M0 Spike Actions (r2)").expandable(true));
        items.push(
            TreeItem::new("spike:gradle_run", "Run S-02/S-03: Gradle Run Panel -> Install -> Start")
                .parent("section:spike"),
        );
        items.push(
            TreeItem::new(
                "spike:gradle_terminal",
                "Run S-02b/S-03: Gradle Terminal Session -> Install -> Start",
            )
            .parent("section:spike"),
        );
        items.push(
            TreeItem::new("spike:logcat_native", "Run S-04a: Open ProcessLog Logcat")
                .parent("section:spike"),
        );
        items.push(
            TreeItem::new("spike:logcat_web", "Run S-04b: Open WebView PTY Logcat")
                .parent("section:spike"),
        );
        items.push(
            TreeItem::new("spike:launch_avd", "Launch Android Emulator (AVD)")
                .parent("section:spike"),
        );

        let mut v = View::new(Body::Tree(items))
            .button(Button::new("btn:refresh", "Refresh").icon("refresh"))
            .button(Button::new("btn:logcat", "Logcat").icon("run"));
        if !self.last_status.is_empty() {
            v = v.status(&self.last_status);
        }
        Ok(v)
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if view == VIEW_LOGCAT {
            if let ViewEvent::Message(raw) = event
                && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
                && val.get("type").and_then(|v| v.as_str()) == Some("ready")
            {
                self.ensure_loaded();
                if let Some(serial) = self.active_serial.clone() {
                    let payload = serde_json::json!({
                        "type": "context",
                        "serial": serial,
                        "args": ["-s", serial, "logcat", "-v", "threadtime", "-T", "100"],
                    })
                    .to_string();
                    let _ = host::post_view_message(VIEW_LOGCAT, &payload);
                }
            }
            return Ok(());
        }

        if view != VIEW_DEVICES {
            return Ok(());
        }

        match event {
            ViewEvent::Button(id) => match id.as_str() {
                "btn:refresh" => {
                    let _ = self.refresh_devices()?;
                }
                "btn:logcat" => {
                    let _ = self.open_process_logcat()?;
                }
                _ => {}
            },
            ViewEvent::Activate(key) => {
                if let Some(serial) = key.strip_prefix("dev:") {
                    self.active_serial = Some(serial.to_owned());
                    let _ = host::storage::set(STORAGE_ACTIVE_DEVICE, serial);
                    self.last_status = format!("Active device: {serial}");
                    host::refresh_view(VIEW_DEVICES);
                } else if key == "hint:no_devices" || key == "section:env_warning" {
                    let _ = self.refresh_devices()?;
                } else if key == "spike:gradle_run" {
                    let _ = self.start_m0_gradle_run(ctx)?;
                } else if key == "spike:gradle_terminal" {
                    let _ = self.start_m0_gradle_terminal(ctx)?;
                } else if key == "spike:logcat_native" {
                    let _ = self.open_process_logcat()?;
                } else if key == "spike:logcat_web" {
                    let _ = self.open_webview_logcat()?;
                } else if key == "spike:launch_avd" {
                    let _ = self.launch_emulator()?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl RunConfigurations for AndroidOToolkit {
    fn configurations(&mut self, _project_root: &str) -> Vec<PluginRunConfiguration> {
        vec![PluginRunConfiguration {
            id: RUN_CONFIG_M0_ID.into(),
            name: "Android: app (debug) [M0]".into(),
            program: "gradle".into(),
            args: vec![":app:assembleDebug".into()],
            cwd: None,
            test: false,
            framework: None,
        }]
    }
}

fn parse_devices_minimal(stdout: &str) -> Vec<SpikeDevice> {
    let mut devices = Vec::new();
    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with("List of devices attached")
            || line.starts_with("* daemon")
        {
            continue;
        }
        let mut parts = line.split_ascii_whitespace();
        let Some(serial) = parts.next() else { continue };
        let Some(state) = parts.next() else { continue };
        let mut model = None;
        for token in parts {
            if let Some(v) = token.strip_prefix("model:") {
                model = Some(v.replace('_', " "));
            }
        }
        devices.push(SpikeDevice {
            serial: serial.to_owned(),
            state: state.to_owned(),
            model,
        });
    }
    devices
}

register_plugin!(AndroidOToolkit, views, run_configurations);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_devices_minimal_handles_crlf_daemon_noise_and_model() {
        let sample = "* daemon not running; starting now at tcp:5037\r\n\
                      * daemon started successfully\r\n\
                      List of devices attached\r\n\
                      emulator-5554          device product:sdk_gphone64_arm64 model:Medium_Phone_API_37 device:emu64a transport_id:1\r\n\
                      3A121FDH300012         unauthorized transport_id:2\r\n";
        let devices = parse_devices_minimal(sample);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].serial, "emulator-5554");
        assert_eq!(devices[0].state, "device");
        assert_eq!(devices[0].model.as_deref(), Some("Medium Phone API 37"));
        assert_eq!(devices[1].serial, "3A121FDH300012");
        assert_eq!(devices[1].state, "unauthorized");
    }

    #[test]
    fn run_configurations_uses_declared_gradle_program() {
        let mut plugin = AndroidOToolkit::default();
        let configs = plugin.configurations("/tmp/sample");
        assert_eq!(configs.len(), 1);
        assert_eq!(configs[0].id, RUN_CONFIG_M0_ID);
        assert_eq!(configs[0].program, "gradle");
        assert_eq!(configs[0].args, vec![":app:assembleDebug"]);
    }
}
