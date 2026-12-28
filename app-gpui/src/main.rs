use beacn_linx_core::worker::Connection;
use std::path::PathBuf;

fn main() {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    #[cfg(feature = "perf-harness")]
    if let Some(index) = args.iter().position(|arg| arg == "--benchmark") {
        args.remove(index);
        let mut scene = "map-active".to_string();
        let mut seconds = 20u64;
        let mut apps = 32usize;
        let mut iter = args.into_iter();
        while let Some(arg) = iter.next() {
            let value = iter.next().unwrap_or_default();
            match arg.as_str() {
                "--scene" => scene = value,
                "--seconds" => seconds = value.parse().unwrap_or(0),
                "--apps" => apps = value.parse().unwrap_or(0),
                _ => { eprintln!("Unknown benchmark option: {arg}"); std::process::exit(2); }
            }
        }
        if let Err(error) = beacn_linx_gpui::link_ui::run_benchmark(scene, seconds, apps) {
            eprintln!("Benchmark refused: {error}");
            std::process::exit(2);
        }
        return;
    }
    #[cfg(all(feature = "native-control", target_os = "linux"))]
    if let Some(index) = args.iter().position(|a| a == "--control-socket") {
        if index + 1 >= args.len() {
            eprintln!("--control-socket requires a private Unix socket path");
            std::process::exit(2);
        }
        let path = PathBuf::from(args.remove(index + 1));
        args.remove(index);
        if let Err(error) = beacn_linx_gpui::control::configure(path) {
            eprintln!("Native control: {error}");
            std::process::exit(2);
        }
    }
    #[cfg(all(feature = "ui-qualification", target_os = "linux"))]
    if let Some(index) = args.iter().position(|a| a == "--capture-frame") {
        if index + 1 >= args.len() {
            eprintln!("--capture-frame requires an exclusive output file");
            std::process::exit(2);
        }
        let path = PathBuf::from(args.remove(index + 1));
        args.remove(index);
        beacn_linx_gpui::diagnostics::configure(path);
    }
    if args == ["--version"] {
        println!("LinX {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args == ["--help"] {
        println!(
            "LinX {}\nDefault: read-only application discovery.\n--studio: Link Console (studio-enabled build); four Link Out channels and four Link In returns on BEACN Studio, any application on any channel, BEACN App publication. One LinX per session: launching it again shows the running window. Closing the window keeps LinX in the tray.\n--studio-legacy: earlier single-application desktop session.\n--start-hidden: with --studio, start in the tray (minimized without one).\n--map: with --studio, open or close the Sound map over the screen (bind it to a keyboard shortcut).\n--headless: with --studio, run like BEACN Link on Windows: routing and the tray only, no window or interface until one is opened.\nOptional: --private-runtime PATH --core NAME\nOptional: --software-renderer (Linux; installed Mesa CPU Vulkan, this process only)\nOptional: --control-socket PATH (private same-user diagnostics and screenshots; off unless given)\nOptional: --version (print the version and exit)",
            env!("CARGO_PKG_VERSION")
        );
        #[cfg(feature = "perf-harness")]
        println!("Benchmark build: --benchmark [--scene map-idle|map-active|map-minimal|map-reopen|mixer-active|mixer-idle|picker-scroll|list-scroll|drag|repeated-open-close] [--seconds N] [--apps 4|16..64] (map-minimal, map-reopen and mixer need 4, picker-scroll needs 32, list-scroll needs 16..64, private session runner required)");
        #[cfg(all(feature = "perf-harness", feature = "blood-control"))]
        println!("Private desktop comparison: --benchmark --scene worker-active|worker-idle --apps 4 --seconds 6");
        #[cfg(all(feature = "blood-control", target_os = "linux"))]
        println!("--blood-desktop: with --studio, use the bundled linx-console for the mixer and Sound Map. Fall back to the Rust UI if unavailable.");
        return;
    }
    let software = args
        .iter()
        .filter(|a| a.as_str() == "--software-renderer")
        .count();
    if software == 1 {
        args.retain(|a| a != "--software-renderer");
    }
    // The Link Console: persistent Link channels (default Studio mode).
    #[cfg(all(feature = "link", target_os = "linux"))]
    {
        let headless = args.iter().any(|a| a == "--headless");
        let hidden = headless || args.iter().any(|a| a == "--start-hidden");
        let map = args.iter().any(|a| a == "--map");
        let rest: Vec<_> = args
            .iter()
            .filter(|a| *a != "--start-hidden" && *a != "--map" && *a != "--headless")
            .map(String::as_str)
            .collect();
        let bundled = cfg!(feature = "blood-control")
            && matches!(
                rest.as_slice(),
                ["--studio", "--blood-desktop"] | ["--blood-desktop", "--studio"]
            );
        if rest == ["--studio"] || bundled {
            use beacn_linx_gpui::single_instance::{claim, Claim};
            if bundled && std::env::var_os("LINX_BLOOD_MONITOR").is_some() {
                eprintln!("--blood-desktop cannot be combined with a read-only monitor.");
                std::process::exit(2);
            }
            // Before anything touches PipeWire, the Studio or the control
            // socket: a second launch only asks the running LinX to show.
            let instance = match claim(hidden, map) {
                Ok(Claim::Primary(instance)) => Some(instance),
                Ok(Claim::Running(Ok(()))) => {
                    eprintln!(
                        "LinX is already running{}",
                        if map {
                            "; toggling the Sound map."
                        } else if hidden {
                            "."
                        } else {
                            "; showing it."
                        }
                    );
                    return;
                }
                Ok(Claim::Running(Err(error))) => {
                    eprintln!("LinX is already running but did not answer: {error}");
                    std::process::exit(1);
                }
                Err(error) => {
                    eprintln!("LinX single-instance check unavailable: {error}");
                    None
                }
            };
            apply_software_renderer(software == 1);
            // Arguments to reuse for launch at login.
            let mut login = vec!["--studio".to_string()];
            if bundled {
                // Headless re-exec and Settings both use this argument list.
                login.push("--blood-desktop".into());
            }
            if software == 1 {
                login.push("--software-renderer".into());
            }
            if headless {
                // No window or interface toolkit until one is asked for.
                beacn_linx_gpui::headless::run(instance, login);
                return;
            }
            #[cfg(feature = "blood-control")]
            if bundled && instance.is_some() {
                // Select the sibling of the actual executable even when launched
                // via a symlink. Never resolve a control client through PATH.
                let viewer = std::env::current_exe().map(|p| p.with_file_name("linx-console"));
                // SAFETY: startup is still single-threaded. The child gets
                // the existing private control channels from the Link worker.
                unsafe {
                    std::env::remove_var("LINX_BLOOD_CONTROL");
                    if let Ok(path) = viewer {
                        std::env::set_var("LINX_BLOOD_CONTROL", path);
                        std::env::set_var("LINX_WAYLAND_ACTIVATION", "1");
                    }
                }
            }
            // Decide startup ownership before GPUI takes the environment
            // token for its first surface (which could be a different one).
            let blood_desktop = beacn_linx_gpui::link_ui::use_blood_desktop(instance.as_ref());
            let startup = if blood_desktop {
                let token = std::env::var("XDG_ACTIVATION_TOKEN").ok();
                // SAFETY: still single-threaded, before GPUI or the Link worker.
                unsafe { std::env::remove_var("XDG_ACTIVATION_TOKEN") };
                token.filter(|t| beacn_linx_gpui::single_instance::valid_token(t))
            } else {
                None
            };
            beacn_linx_gpui::link_ui::run(hidden, map, login, instance, blood_desktop, startup);
            return;
        }
    }
    let connection = match args.as_slice() {
        [] => Connection::Desktop,
        #[cfg(all(feature = "studio", target_os = "linux"))]
        [flag] if flag == "--studio" || flag == "--studio-legacy" => Connection::Studio,
        [a, r, b, c] if a == "--private-runtime" && b == "--core" => Connection::Private {
            runtime: PathBuf::from(r),
            core: c.clone(),
        },
        _ => {
            eprintln!("Unknown arguments. Use --help.");
            std::process::exit(2);
        }
    };
    apply_software_renderer(software == 1);
    beacn_linx_gpui::ui::run(connection);
}

fn apply_software_renderer(enabled: bool) {
    if enabled {
        #[cfg(target_os = "linux")]
        {
            let manifest = [
                "/usr/share/vulkan/icd.d/lvp_icd.json",
                "/usr/share/vulkan/icd.d/lvp_icd.x86_64.json",
            ]
            .into_iter()
            .find(|path| std::path::Path::new(path).is_file());
            let Some(manifest) = manifest else {
                eprintln!("Installed Mesa CPU renderer is unavailable.");
                std::process::exit(2);
            };
            // Select a system-installed renderer before GPUI creates threads.
            // No driver installation, file changes or global environment edits.
            unsafe {
                std::env::set_var("VK_DRIVER_FILES", manifest);
                std::env::set_var("VK_ICD_FILENAMES", manifest);
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            eprintln!("Software renderer selection is currently Linux-only.");
            std::process::exit(2);
        }
    }
}
