//! Parse-time bounds on `--max-cells`.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_graphula"))
        .args(args)
        .output()
        .expect("spawn graphula")
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn max_cells_above_ceiling_is_rejected_by_every_2d_command() {
    // tune2d sweeps with only the crossed cells held, so its ceiling is higher.
    let cmds: [(&[&str], &str, &str); 5] = [
        (
            &["atlas2d", "g.json", "--axis-x", "a", "--axis-y", "b"],
            "1000001",
            "1000000",
        ),
        (
            &["optimize2d", "g.json", "--axis-x", "a", "--axis-y", "b"],
            "1000001",
            "1000000",
        ),
        (
            &["flip2d", "g.json", "--axis-x", "a", "--axis-y", "b"],
            "1000001",
            "1000000",
        ),
        (
            &["export-html", "g.json", "--axis-x", "a", "--axis-y", "b"],
            "1000001",
            "1000000",
        ),
        (
            &["tune2d", "g.json", "--param-x", "a", "--param-y", "b"],
            "16777217",
            "16777216",
        ),
    ];
    for (base, over, max) in cmds {
        let mut args = base.to_vec();
        args.extend(["--max-cells", over]);
        let o = run(&args);
        assert_eq!(o.status.code(), Some(1), "{:?}", base);
        let want = format!("--max-cells {} exceeds the maximum of {}", over, max);
        assert!(stderr(&o).contains(&want), "{:?}: {}", base, stderr(&o));
    }
}

#[test]
fn max_cells_at_ceiling_passes_the_bound_check() {
    for (base, at) in [
        (["atlas2d", "--axis-x", "a", "--axis-y", "b"], "1000000"),
        (["tune2d", "--param-x", "a", "--param-y", "b"], "16777216"),
    ] {
        let mut args = vec![base[0], "missing.json"];
        args.extend(&base[1..]);
        args.extend(["--max-cells", at]);
        let o = run(&args);
        assert!(
            !stderr(&o).contains("exceeds the maximum"),
            "{:?}: {}",
            base,
            stderr(&o)
        );
    }
}
