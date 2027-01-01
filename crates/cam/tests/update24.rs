mod common;
use common::program;
use solidjak_cam::{
    post::mach4::Mach4Options,
    program::{Computed, FacingParams},
    stocksim::ZMap,
    *,
};

fn facing() -> (NcProgram, Computed) {
    let lib = ToolLibrary::standard(4150.);
    let face =
        Operation::new("Planen", 3, OperationKind::Facing(FacingParams { top: None, depth: 0.5, stepdown: None, stepover: None, overrun: 2. }));
    let p = program(Setup::new("S", [60., 30., 10.]), vec![face]);
    let c = p.compute(&lib).unwrap();
    (p, c)
}
fn check(p: &NcProgram, c: &Computed) -> Result<(), String> {
    preflight::check(p, c, &Mach4Options::default(), ZMap::new(&p.setup.stock, 0.1, 1000000, None))
}
#[test]
fn normal_program_and_notice_are_allowed() {
    let (mut p, mut c) = facing();
    c.warnings.push("Nur ein Hinweis".into());
    for mode in [ToolChangeMode::ManualStop, ToolChangeMode::SeparateFiles, ToolChangeMode::Automatic] {
        p.machine.tool_change = mode;
        check(&p, &c).unwrap();
    }
}
#[test]
fn invalid_tool_and_blocker_stop_export() {
    let (p, mut c) = facing();
    c.sections[0].tool.flute_length = 0.25;
    assert!(check(&p, &c).unwrap_err().contains("Schneidenlänge"));
    c.sections[0].tool.flute_length = 20.;
    c.blockers.push("Stopp".into());
    assert_eq!(check(&p, &c).unwrap_err(), "Stopp");
}
#[test]
fn each_machine_limit_is_enforced() {
    let (p, c) = facing();
    for axis in ["X", "Y", "Z"] {
        let mut a = p.clone();
        match axis {
            "X" => a.machine.x.max = 1.,
            "Y" => a.machine.y.max = 1.,
            _ => a.machine.z.min = -1.,
        }
        let err = check(&a, &c).unwrap_err();
        assert!(err.contains(&format!("Achse {axis}")), "{err}");
    }
}
#[test]
fn unverified_manual_code_cannot_bypass_simulation() {
    let (p, mut c) = facing();
    c.after.push(ManualNcParams { kind: ManualKind::PassThrough, text: "G0 X1234".into(), seconds: 0. });
    assert!(check(&p, &c).unwrap_err().contains("manuellen"));
}
#[test]
fn rapid_into_stock_is_rejected() {
    let (p, mut c) = facing();
    let t = &mut c.sections[0].toolpath;
    t.moves.clear();
    t.rapid([10., 10., 5.]);
    t.rapid([10., 10., -3.]);
    t.line([20., 10., -3.], 50.);
    t.rapid([20., 10., 5.]);
    let err = check(&p, &c).unwrap_err();
    assert!(err.contains("Kollision im Eilgang"), "{err}");
}
#[test]
fn between_endpoints_arc_exceeds_x_travel() {
    let (mut p, mut c) = facing();
    let t = &mut c.sections[0].toolpath;
    t.moves.clear();
    t.rapid([10., 10., 5.]);
    t.line([10., 10., -0.1], 50.);
    t.arc([10., 20., -0.1], [10., 15.], false, 50.);
    t.rapid([10., 20., 5.]);
    let model = kinematics::MachineModel::jak_v22();
    p.machine.x.max = 14.999 - kinematics::work_home_gauge(&model, &p.setup, model.tool_gauge(&c.sections[0].tool))[0];
    assert!(check(&p, &c).unwrap_err().contains("Achse X"));
}
#[test]
fn unsafe_extension_and_ambiguous_numbers_are_rejected() {
    let (p, c) = facing();
    let opts = Mach4Options { extension: "../tap".into(), ..Default::default() };
    assert!(preflight::check(&p, &c, &opts, ZMap::new(&p.setup.stock, 0.1, 1000000, None)).is_err());
    let mut p = p;
    p.number = 0;
    assert!(check(&p, &c).is_err());
}

#[test]
fn vise_on_the_cut_plane_blocks_facing() {
    let (mut p, c) = facing();
    p.setup.fixture = Some(fixture::FixtureSetup::new("wabeco_40592"));
    let e = check(&p, &c).unwrap_err();
    assert!(e.contains("Spannmittel"), "{e}");
}

#[test]
fn cut_below_the_table_is_blocked() {
    let (mut p, c) = facing();
    p.setup.stock.min[2] = -0.3;
    let err = check(&p, &c).unwrap_err();
    assert!(err.contains("Tischhöhe"), "{err}");
}

#[test]
fn reattaching_the_model_checks_material_already_cut_in_a_previous_setup() {
    let (p, c) = facing();
    let stock = &p.setup.stock;
    let mut prev = ZMap::new(stock, 0.25, 100000, None);
    prev.stamp(&stocksim::SimCutter::of(&c.sections[0].tool), [12., 12., -1.], 0);
    let z = ZMap::carried(&prev, |q| q, stock, 0.25, 100000, None);
    let mesh = common::height_mesh(&|_, _| Some(0.), [0., 0.], [60., 30.], 2., -10.);
    assert!(z.tiles_made() > 0);
    let z = z.with_model(Some(std::sync::Arc::new(mesh)));
    assert!(z.z_near(12., 12.) < -0.9);
    assert_eq!(z.model_at(48, 48), Some(0.));
    let err = preflight::check(&p, &c, &Default::default(), z).unwrap_err();
    assert!(err.contains("Teil verletzt"), "{err}");
}

#[test]
fn unknown_drill_cycles_do_not_silently_use_an_approximation() {
    let (mut p, _) = facing();
    let lib = ToolLibrary::standard(4150.);
    let drill = lib.tools.iter().find(|t| t.kind == ToolKind::Drill).unwrap();
    p.operations = vec![Operation::new(
        "Bohren",
        drill.number,
        OperationKind::Drilling(program::DrillParams {
            holes: vec![[20., 10.]],
            top: None,
            depth: 2.,
            tip_through: false,
            cycle: toolpath::DrillCycle::Simple,
            peck: None,
            chip_back: 0.1,
            optimize_order: false,
            breakthrough: 0.,
        }),
    )];
    let c = p.compute(&lib).unwrap();
    let opts = Mach4Options { canned_cycles: true, ..Default::default() };
    let err = preflight::check(&p, &c, &opts, ZMap::new(&p.setup.stock, 0.1, 1000000, None)).unwrap_err();
    assert!(err.contains("Bohrzyklen"), "{err}");
    check(&p, &c).unwrap();
}
