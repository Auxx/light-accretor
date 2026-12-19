//! Prototype probe (Linux preview, Task 1): what does the Wayland compositor (KWin) offer for the preview?
//!
//! Connects to `$WAYLAND_DISPLAY` without Qt and prints the globals, the `wl_shm` formats, the colour manager's
//! features, transfer functions and primaries, the preferred image description of each output and of a test
//! surface, and whether the image descriptions the preview would use can be created.
//! Run it with HDR on and with HDR off and keep both outputs in the plan's notes.

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("Linux only");
}

#[cfg(target_os = "linux")]
fn main() {
    if let Err(e) = probe::run() {
        eprintln!("probe failed: {e}");
        std::process::exit(1);
    }
}

#[cfg(target_os = "linux")]
mod probe {
    use anyhow::{Context, Result};
    use std::fmt::Debug;
    use wayland_client::protocol::{
        wl_compositor::WlCompositor,
        wl_output::{self, WlOutput},
        wl_registry::{self, WlRegistry},
        wl_shm::{self, WlShm},
        wl_surface::WlSurface,
    };
    use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
    use wayland_protocols::wp::color_management::v1::client::{
        wp_color_management_output_v1::WpColorManagementOutputV1,
        wp_color_management_surface_feedback_v1::WpColorManagementSurfaceFeedbackV1,
        wp_color_manager_v1::{self, Feature, Primaries, TransferFunction, WpColorManagerV1},
        wp_image_description_creator_params_v1::WpImageDescriptionCreatorParamsV1,
        wp_image_description_info_v1::{self, WpImageDescriptionInfoV1},
        wp_image_description_v1::{self, WpImageDescriptionV1},
    };

    /// User data of every object: what to print in front of its events, and whether the compositor allows
    /// `get_information` on the description (only the ones it made itself: outputs and preferred of a surface).
    struct Tag {
        label: String,
        info: bool,
    }

    #[derive(Default)]
    struct State {
        globals: Vec<(u32, String, u32)>,
        shm_formats: Vec<WEnum<wl_shm::Format>>,
        features: Vec<WEnum<Feature>>,
        tfs: Vec<WEnum<TransferFunction>>,
        primaries: Vec<WEnum<Primaries>>,
        intents: Vec<String>,
        manager_done: bool,
    }

    fn name<T: Debug>(w: &WEnum<T>) -> String {
        match w {
            WEnum::Value(v) => format!("{v:?}"),
            WEnum::Unknown(n) => format!("Unknown({n})"),
        }
    }

    fn mark(present: bool) -> &'static str {
        if present { "PRESENT" } else { "absent" }
    }

    fn tag(label: &str, info: bool) -> Tag {
        Tag {
            label: label.to_string(),
            info,
        }
    }

    pub fn run() -> Result<()> {
        let conn = Connection::connect_to_env().context("cannot connect to $WAYLAND_DISPLAY")?;
        let mut queue = conn.new_event_queue::<State>();
        let qh = queue.handle();
        let mut st = State::default();
        let registry = conn.display().get_registry(&qh, ());
        queue.roundtrip(&mut st)?;

        println!("== 1. Globals");
        for (_, iface, version) in &st.globals {
            println!("  {iface} v{version}");
        }
        let find = |iface: &str| st.globals.iter().find(|g| g.1 == iface).map(|g| (g.0, g.2));
        println!("Of interest:");
        for iface in [
            "wl_compositor",
            "wl_subcompositor",
            "wl_shm",
            "wp_color_manager_v1",
            "wp_viewporter",
            "wp_fractional_scale_manager_v1",
            "wp_single_pixel_buffer_manager_v1",
            "zwp_linux_dmabuf_v1",
        ] {
            match find(iface) {
                Some((_, v)) => println!("  {iface}: version {v}"),
                None => println!("  {iface}: ABSENT"),
            }
        }
        let output_globals: Vec<(u32, u32)> = st
            .globals
            .iter()
            .filter(|g| g.1 == "wl_output")
            .map(|g| (g.0, g.2))
            .collect();
        println!("  wl_output: {} output(s)", output_globals.len());

        // Bind what we use, at the highest version both sides know.
        let compositor = find("wl_compositor").map(|(n, v)| registry.bind::<WlCompositor, _, _>(n, v.min(4), &qh, ()));
        if let Some((n, _)) = find("wl_shm") {
            registry.bind::<WlShm, _, _>(n, 1, &qh, ());
        }
        let outputs: Vec<WlOutput> = output_globals
            .iter()
            .enumerate()
            .map(|(i, (n, v))| {
                registry.bind::<WlOutput, _, _>(*n, (*v).min(4), &qh, tag(&format!("wl_output #{i}"), false))
            })
            .collect();
        // Version 3 has `get_image_description` on the manager and `ready2`; 1 and 2 only differ in deprecations.
        let manager =
            find("wp_color_manager_v1").map(|(n, v)| registry.bind::<WpColorManagerV1, _, _>(n, v.min(3), &qh, ()));
        // wl_shm formats and the manager's capabilities arrive as events after the binds; the manager ends with `done`.
        for _ in 0..3 {
            queue.roundtrip(&mut st)?;
        }

        println!("\n== 2. wl_shm formats");
        if st.shm_formats.is_empty() {
            println!("  (none reported)");
        }
        for f in &st.shm_formats {
            println!("  {} = {:#010x}", name(f), format_code(f));
        }
        use wl_shm::Format as F;
        for (label, f) in [
            ("Abgr16161616f", F::Abgr16161616f),
            ("Xbgr16161616f", F::Xbgr16161616f),
            ("Abgr16161616", F::Abgr16161616),
            ("Xbgr16161616", F::Xbgr16161616),
            ("Abgr2101010", F::Abgr2101010),
            ("Xbgr2101010", F::Xbgr2101010),
        ] {
            println!(
                "  {label}: {}",
                mark(st.shm_formats.iter().any(|x| matches!(x, WEnum::Value(v) if *v == f)))
            );
        }

        println!("\n== 3. wp_color_manager_v1");
        let Some(manager) = manager else {
            println!("  ABSENT: no colour management on this compositor");
            return Ok(());
        };
        println!("  done event received: {}", st.manager_done);
        println!("  supported_intent: {}", st.intents.join(", "));
        println!("  supported_feature:");
        for f in &st.features {
            println!("    {}", name(f));
        }
        println!("  supported_tf_named:");
        for f in &st.tfs {
            println!("    {}", name(f));
        }
        println!("  supported_primaries_named:");
        for f in &st.primaries {
            println!("    {}", name(f));
        }
        // Snapshots, so that the closures don't borrow `st` across the roundtrips below.
        let (features, tfs, primaries) = (st.features.clone(), st.tfs.clone(), st.primaries.clone());
        let has_f = |f: Feature| features.iter().any(|x| matches!(x, WEnum::Value(v) if *v == f));
        let has_tf = |t: TransferFunction| tfs.iter().any(|x| matches!(x, WEnum::Value(v) if *v == t));
        let has_p = |p: Primaries| primaries.iter().any(|x| matches!(x, WEnum::Value(v) if *v == p));
        println!("  Highlights:");
        for (l, f) in [
            ("windows_scrgb", Feature::WindowsScrgb),
            ("set_luminances", Feature::SetLuminances),
            ("extended_target_volume", Feature::ExtendedTargetVolume),
            ("set_primaries (custom primaries)", Feature::SetPrimaries),
            ("parametric", Feature::Parametric),
            ("icc_v2_v4", Feature::IccV2V4),
            ("set_mastering_display_primaries", Feature::SetMasteringDisplayPrimaries),
        ] {
            println!("    feature {l}: {}", mark(has_f(f)));
        }
        for (l, t) in [
            ("ext_linear", TransferFunction::ExtLinear),
            ("st2084_pq", TransferFunction::St2084Pq),
            ("hlg", TransferFunction::Hlg),
            ("srgb (deprecated since v2)", TransferFunction::Srgb),
            (
                "compound_power_2_4 (v2, the sRGB curve)",
                TransferFunction::CompoundPower24,
            ),
            ("gamma22", TransferFunction::Gamma22),
        ] {
            println!("    tf {l}: {}", mark(has_tf(t)));
        }
        for (l, p) in [
            ("srgb", Primaries::Srgb),
            ("adobe_rgb", Primaries::AdobeRgb),
            ("display_p3", Primaries::DisplayP3),
            ("bt2020", Primaries::Bt2020),
        ] {
            println!("    primaries {l}: {}", mark(has_p(p)));
        }

        println!("\n== 4. Outputs (each output's preferred image description)");
        for (i, o) in outputs.iter().enumerate() {
            println!("  -- wl_output #{i}");
            let co = manager.get_output(o, &qh, ());
            let l = format!("output #{i} description");
            // Version 1 of the manager has no `get_image_description`, but the output's one is in every version.
            co.get_image_description(&qh, tag(&l, true));
        }
        for _ in 0..4 {
            queue.roundtrip(&mut st)?;
        }

        println!("\n== 5. Test surface (never mapped: no xdg_toplevel, so KWin may answer with its default)");
        if let Some(compositor) = &compositor {
            let surface = compositor.create_surface(&qh, ());
            let fb = manager.get_surface_feedback(&surface, &qh, ());
            fb.get_preferred(&qh, tag("surface preferred", true));
            if has_f(Feature::Parametric) {
                fb.get_preferred_parametric(&qh, tag("surface preferred_parametric", true));
            }
            for _ in 0..4 {
                queue.roundtrip(&mut st)?;
            }
        }

        println!("\n== 6. Image descriptions the preview would create (client-made: ready or failed only)");
        let mut tries = Vec::new();
        if has_f(Feature::WindowsScrgb) {
            manager.create_windows_scrgb(&qh, tag("(a) create_windows_scrgb", false));
        } else {
            println!("  (a) create_windows_scrgb: skipped, feature not advertised");
        }
        if has_f(Feature::Parametric) {
            use TransferFunction as T;
            let can_lum = has_f(Feature::SetLuminances);
            tries.push((
                "(b) ext_linear + srgb primaries + luminances 0/80/80 nits",
                T::ExtLinear,
                Primaries::Srgb,
                can_lum.then_some((0, 80, 80)),
                false,
            ));
            if has_f(Feature::ExtendedTargetVolume) && has_f(Feature::SetMasteringDisplayPrimaries) {
                tries.push((
                    "(b2) as (b) plus mastering display bt2020 primaries, 0..400 nits (extended target volume)",
                    T::ExtLinear,
                    Primaries::Srgb,
                    can_lum.then_some((0, 80, 80)),
                    true,
                ));
            }
            tries.push(("(c) st2084_pq + bt2020", T::St2084Pq, Primaries::Bt2020, None, false));
            tries.push(("(d) hlg + bt2020", T::Hlg, Primaries::Bt2020, None, false));
            tries.push((
                "(e) gamma22 + display_p3",
                T::Gamma22,
                Primaries::DisplayP3,
                None,
                false,
            ));
            tries.push(("(f) srgb tf + adobe_rgb", T::Srgb, Primaries::AdobeRgb, None, false));
            tries.push((
                "(f2) compound_power_2_4 + adobe_rgb",
                T::CompoundPower24,
                Primaries::AdobeRgb,
                None,
                false,
            ));
        } else {
            println!("  (b)..(g): skipped, feature parametric not advertised");
        }
        // A protocol error is fatal for the connection, so only what is advertised is requested.
        for (label, t, p, lum, mastering) in tries {
            if !has_tf(t) || !has_p(p) {
                println!("  {label}: skipped, tf or named primaries not advertised");
                continue;
            }
            let c = manager.create_parametric_creator(&qh, ());
            c.set_tf_named(t);
            c.set_primaries_named(p);
            if let Some((min, max, reference)) = lum {
                println!("  {label}: setting luminances min {min} max {max} reference {reference} nits");
                c.set_luminances(min * 10000, max, reference);
            }
            if mastering {
                // Adobe RGB-independent: BT.2020 chromaticities (x,y ×1e6).
                c.set_mastering_display_primaries(
                    708_000, 292_000, 170_000, 797_000, 131_000, 46_000, 312_700, 329_000,
                );
                c.set_mastering_luminance(0, 400);
            }
            c.create(&qh, tag(label, false));
        }
        if has_f(Feature::Parametric) && has_f(Feature::SetPrimaries) {
            use TransferFunction as T;
            if has_tf(T::Gamma22) {
                let c = manager.create_parametric_creator(&qh, ());
                c.set_tf_named(T::Gamma22);
                // Adobe RGB (1998): R 0.64,0.33  G 0.21,0.71  B 0.15,0.06  white D65 0.3127,0.3290.
                c.set_primaries(640_000, 330_000, 210_000, 710_000, 150_000, 60_000, 312_700, 329_000);
                c.create(
                    &qh,
                    tag("(g) gamma22 + custom primaries (Adobe RGB chromaticities)", false),
                );
            }
        } else {
            println!("  (g): skipped, set_primaries not advertised");
        }
        for _ in 0..4 {
            queue.roundtrip(&mut st)?;
        }
        println!("\n(probe done)");
        Ok(())
    }

    fn format_code(f: &WEnum<wl_shm::Format>) -> u32 {
        match f {
            WEnum::Value(v) => *v as u32,
            WEnum::Unknown(n) => *n,
        }
    }

    delegate_noop!(State: ignore WlCompositor);
    delegate_noop!(State: ignore WlSurface);
    delegate_noop!(State: ignore WpImageDescriptionCreatorParamsV1);
    // The probe only asks for the current description, so `image_description_changed` and `preferred_changed*`
    // are ignored.
    delegate_noop!(State: ignore WpColorManagementOutputV1);
    delegate_noop!(State: ignore WpColorManagementSurfaceFeedbackV1);

    impl Dispatch<WlRegistry, ()> for State {
        fn event(st: &mut Self, _: &WlRegistry, e: wl_registry::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
            if let wl_registry::Event::Global {
                name,
                interface,
                version,
            } = e
            {
                st.globals.push((name, interface, version));
            }
        }
    }

    impl Dispatch<WlShm, ()> for State {
        fn event(st: &mut Self, _: &WlShm, e: wl_shm::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
            if let wl_shm::Event::Format { format } = e {
                st.shm_formats.push(format);
            }
        }
    }

    impl Dispatch<WlOutput, Tag> for State {
        fn event(_: &mut Self, _: &WlOutput, e: wl_output::Event, t: &Tag, _: &Connection, _: &QueueHandle<Self>) {
            use wl_output::Event as E;
            let l = &t.label;
            match e {
                E::Geometry {
                    x,
                    y,
                    physical_width,
                    physical_height,
                    make,
                    model,
                    transform,
                    ..
                } => println!(
                    "  [{l}] geometry: pos {x},{y}, {physical_width}x{physical_height} mm, {make} {model}, transform {transform:?}"
                ),
                E::Mode {
                    flags,
                    width,
                    height,
                    refresh,
                } => {
                    println!(
                        "  [{l}] mode: {width}x{height} @ {:.3} Hz, flags {flags:?}",
                        refresh as f64 / 1000.0
                    )
                }
                E::Scale { factor } => println!("  [{l}] scale: {factor}"),
                E::Name { name } => println!("  [{l}] name: {name}"),
                E::Description { description } => println!("  [{l}] description: {description}"),
                _ => {}
            }
        }
    }

    impl Dispatch<WpColorManagerV1, ()> for State {
        fn event(
            st: &mut Self,
            _: &WpColorManagerV1,
            e: wp_color_manager_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            use wp_color_manager_v1::Event as E;
            match e {
                E::SupportedIntent { render_intent } => st.intents.push(name(&render_intent)),
                E::SupportedFeature { feature } => st.features.push(feature),
                E::SupportedTfNamed { tf } => st.tfs.push(tf),
                E::SupportedPrimariesNamed { primaries } => st.primaries.push(primaries),
                E::Done => st.manager_done = true,
                _ => {}
            }
        }
    }

    impl Dispatch<WpImageDescriptionV1, Tag> for State {
        fn event(
            _: &mut Self,
            d: &WpImageDescriptionV1,
            e: wp_image_description_v1::Event,
            t: &Tag,
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            use wp_image_description_v1::Event as E;
            match e {
                E::Failed { cause, msg } => println!("  [{}] FAILED: cause {}, message: {msg}", t.label, name(&cause)),
                // `Ready` is the version 1 event (deprecated in 2); with version 3 bound only `Ready2` arrives.
                E::Ready { .. } | E::Ready2 { .. } => {
                    println!("  [{}] ready", t.label);
                    if t.info {
                        d.get_information(qh, tag(&t.label, false));
                    }
                }
                _ => {}
            }
        }
    }

    impl Dispatch<WpImageDescriptionInfoV1, Tag> for State {
        fn event(
            _: &mut Self,
            _: &WpImageDescriptionInfoV1,
            e: wp_image_description_info_v1::Event,
            t: &Tag,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            use wp_image_description_info_v1::Event as E;
            let l = &t.label;
            let f = |v: i32| v as f64 / 1_000_000.0;
            let xy = |a: i32, b: i32| format!("({:.4}, {:.4})", f(a), f(b));
            match e {
                E::IccFile { icc_size, .. } => println!("  [{l}] icc_file: {icc_size} bytes"),
                E::Primaries {
                    r_x,
                    r_y,
                    g_x,
                    g_y,
                    b_x,
                    b_y,
                    w_x,
                    w_y,
                } => println!(
                    "  [{l}] primaries: R {} G {} B {} W {}",
                    xy(r_x, r_y),
                    xy(g_x, g_y),
                    xy(b_x, b_y),
                    xy(w_x, w_y)
                ),
                E::PrimariesNamed { primaries } => println!("  [{l}] primaries_named: {}", name(&primaries)),
                E::TfPower { eexp } => println!("  [{l}] tf_power: exponent {}", eexp as f64 / 10000.0),
                E::TfNamed { tf } => println!("  [{l}] tf_named: {}", name(&tf)),
                E::Luminances {
                    min_lum,
                    max_lum,
                    reference_lum,
                } => println!(
                    "  [{l}] luminances: min {} nits, max {max_lum} nits, reference (SDR white) {reference_lum} nits",
                    min_lum as f64 / 10000.0
                ),
                E::TargetPrimaries {
                    r_x,
                    r_y,
                    g_x,
                    g_y,
                    b_x,
                    b_y,
                    w_x,
                    w_y,
                } => println!(
                    "  [{l}] target_primaries: R {} G {} B {} W {}",
                    xy(r_x, r_y),
                    xy(g_x, g_y),
                    xy(b_x, b_y),
                    xy(w_x, w_y)
                ),
                E::TargetLuminance { min_lum, max_lum } => {
                    println!(
                        "  [{l}] target_luminance: min {} nits, max {max_lum} nits",
                        min_lum as f64 / 10000.0
                    )
                }
                E::TargetMaxCll { max_cll } => println!("  [{l}] target_max_cll: {max_cll} nits"),
                E::TargetMaxFall { max_fall } => println!("  [{l}] target_max_fall: {max_fall} nits"),
                E::Done => println!("  [{l}] (info done)"),
                _ => {}
            }
        }
    }
}
