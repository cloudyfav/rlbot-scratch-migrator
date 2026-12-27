use crate::blocks::*;
use anyhow::{bail, Result};
use serde_json::{json, Value as V};
use std::f64::consts::PI;

fn deg(r: V) -> V {
    div(mul(r, json!(180)), json!(PI))
}
fn single(a: V) -> V {
    call("float32", vec![a])
}
fn signed(a: V) -> V {
    cond(lt(arg("number"), json!(0)), vec![ret(sub(json!(0), a))])
}
fn float32() -> Vec<V> {
    let x = || local("absolute");
    let unit = || local("power");
    let mut body = vec![
        set("absolute", math("abs", arg("number"))),
        cond(eq(x(), json!(0)), vec![ret(json!(0))]),
        set("power", json!(2f64.powi(-126))),
    ];
    for n in [128, 64, 32, 16, 8, 4, 2, 1] {
        let scale = || mul(unit(), json!(2f64.powi(n)));
        body.push(cond(not(lt(x(), scale())), vec![set("power", scale())]));
    }
    body.extend([
        set("power", mul(unit(), json!(536870912))),
        set("rounded", sub(add(unit(), x()), unit())),
        signed(local("rounded")),
        ret(local("rounded")),
    ]);
    body
}
fn fixed() -> Vec<V> {
    let a = || local("magnitude");
    let cents = || local("cents");
    let scaled = || local("scaled");
    let residual = add(
        sub(sub(mul(a(), json!(128)), scaled()), mul(a(), json!(32))),
        mul(a(), json!(4)),
    );
    let digits = || bin("mod", cents(), json!(100));
    vec![
        set("magnitude", math("abs", arg("number"))),
        set("scaled", mul(a(), json!(100))),
        set("cents", block("operator_round", json!({"NUM":scaled()}))),
        cond(
            bin(
                "and",
                eq(sub(cents(), scaled()), json!(0.5)),
                lt(residual, json!(0)),
            ),
            vec![set("cents", sub(cents(), json!(1)))],
        ),
        set(
            "decimal",
            join(vec![math("floor", div(cents(), json!(100))), json!(".")]),
        ),
        cond(
            lt(digits(), json!(10)),
            vec![set("decimal", join(vec![local("decimal"), json!("0")]))],
        ),
        cond(
            lt(arg("number"), json!(0)),
            vec![set("decimal", join(vec![json!("-"), local("decimal")]))],
        ),
        ret(join(vec![local("decimal"), digits()])),
    ]
}
fn parse() -> Vec<V> {
    let len = || block("operator_length", json!({"STRING":arg("text")}));
    let ch = || {
        block(
            "operator_letter_of",
            json!({"LETTER":local("cursor"),"STRING":arg("text")}),
        )
    };
    vec![
        cond(lt(len(), json!(9)), vec![ret(json!("[0,0,0]"))]),
        set("cursor", json!(2)),
        set("vector text", json!("[")),
        block(
            "control_repeat",
            json!({"TIMES":sub(len(),json!(2)),"SUBSTACK":stack(vec![set("vector text",join(vec![local("vector text"),ch()])),set("cursor",add(local("cursor"),json!(1)))])}),
        ),
        set("vector text", join(vec![local("vector text"), json!("]")])),
        cond(
            bin("contains", comp(local("vector text"), "x"), json!("ERR:")),
            vec![ret(json!("[0,0,0]"))],
        ),
        ret(local("vector text")),
    ]
}
pub fn index(n: usize) -> V {
    if n == 1 {
        ours()
    } else {
        sub(json!(n - 1), gt(ours(), json!(n - 2)))
    }
}
pub fn position(name: &str, vel: bool) -> V {
    let (op, idx) = if name == "ball" {
        (
            if vel {
                "gamePacketBallVelocity"
            } else {
                "gamePacketBallLocation"
            },
            json!(0),
        )
    } else {
        (
            if vel {
                "gamePacketPlayerVelocity"
            } else {
                "gamePacketPlayerPosition"
            },
            index(car(name).unwrap()),
        )
    };
    call("field vector", vec![sw(op, json!({"INDEX":idx}))])
}
pub fn car(name: &str) -> Option<usize> {
    name.strip_prefix("player-")?
        .parse::<usize>()
        .ok()
        .filter(|n| *n > 0 && *n <= 256)
}
pub fn angle(i: V, key: &str) -> V {
    deg(single(rot(i, key)))
}
pub fn yaw(i: V) -> V {
    call("field yaw", vec![single(rot(i, "yaw"))])
}
pub fn flip(blue: bool) -> V {
    if blue {
        player(ours(), "team")
    } else {
        json!(0)
    }
}
pub fn side(i: V, blue: bool) -> V {
    sub(
        mul(math("abs", sub(player(i, "team"), flip(blue))), json!(2)),
        json!(1),
    )
}
pub fn capture(v: V) -> V {
    call("store vector", vec![v])
}
fn millis() -> V {
    block(
        "operator_round",
        json!({"NUM":mul(block("sensing_dayssince2000",json!({})),json!(86400000))}),
    )
}
pub fn tick() -> V {
    call("next packet", vec![local("frame")])
}
pub fn install(g: &mut Builder, blue: bool) -> Result<()> {
    while let Some(name) = g.used.difference(&g.made).next().cloned() {
        let x = || arg("x");
        let y = || arg("y");
        let v = || arg("vector");
        let a = |k: &str| comp(v(), k);
        let f = |k: &str| call("two decimals", vec![a(k)]);
        let delta = || local("correction");
        let (params, body): (Vec<&str>, Vec<V>) = match name.as_str() {
            "both" | "either" => (
                vec!["first", "second"],
                vec![ret(bin(
                    if name == "both" { "and" } else { "or" },
                    not(not(arg("first"))),
                    not(not(arg("second"))),
                ))],
            ),
            "sine" => {
                let angle = || local("acute angle");
                let s = || local("sine value");
                let correction = mul(sub(angle(), math("asin", s())), json!(PI / 180.));
                (
                    vec!["degrees"],
                    vec![
                        set("acute angle", arg("degrees")),
                        cond(
                            gt(angle(), json!(90)),
                            vec![set("acute angle", sub(json!(180), angle()))],
                        ),
                        cond(
                            lt(angle(), json!(-90)),
                            vec![set("acute angle", sub(json!(-180), angle()))],
                        ),
                        set("sine value", math("sin", angle())),
                        ret(add(s(), mul(correction, math("cos", angle())))),
                    ],
                )
            }
            "float32" => (vec!["number"], float32()),
            "two decimals" => (vec!["number"], fixed()),
            "store vector" => (
                vec!["vector"],
                vec![ret(join(vec![
                    json!("("),
                    f("x"),
                    json!(", "),
                    f("y"),
                    json!(", "),
                    f("z"),
                    json!(")"),
                ]))],
            ),
            "read vector" => (vec!["text"], parse()),
            "vector" => (vec!["x", "y", "z"], vec![ret(vector(x(), y(), arg("z")))]),
            "magnitude" => {
                let sq = |k: &str| mul(a(k), a(k));
                (
                    vec!["vector"],
                    vec![ret(math("sqrt", add(add(sq("x"), sq("y")), sq("z"))))],
                )
            }
            "normalize" => (
                vec!["vector"],
                vec![
                    set("length", call("magnitude", vec![v()])),
                    cond(eq(local("length"), json!(0)), vec![ret(v())]),
                    ret(sw(
                        "vectorScale",
                        json!({"A":v(),"S":div(json!(1),local("length"))}),
                    )),
                ],
            ),
            "distance XY" => {
                let squared = |key: &str| {
                    let diff = sub(comp(arg("from"), key), comp(arg("to"), key));
                    mul(diff.clone(), diff)
                };
                (
                    vec!["from", "to"],
                    vec![ret(math("sqrt", add(squared("x"), squared("y"))))],
                )
            }
            "clamp" => {
                let val = || add(arg("value"), json!(0));
                let hi = || add(arg("max"), json!(0));
                let lo = || add(arg("min"), json!(0));
                (
                    vec!["value", "min", "max"],
                    vec![
                        cond(gt(lo(), hi()), vec![ret(lo())]),
                        cond(gt(val(), hi()), vec![ret(hi())]),
                        cond(lt(val(), lo()), vec![ret(lo())]),
                        ret(val()),
                    ],
                )
            }
            "field vector" => {
                let scaled = |k: &str| div(single(a(k)), json!(32));
                (
                    vec!["vector"],
                    vec![
                        cond(eq(v(), json!("null")), vec![ret(json!("[0,0,0]"))]),
                        set("orientation", sub(json!(1), mul(json!(2), flip(blue)))),
                        ret(vector(
                            mul(scaled("x"), sub(json!(0), local("orientation"))),
                            mul(scaled("y"), local("orientation")),
                            scaled("z"),
                        )),
                    ],
                )
            }
            "field yaw" => {
                let r = || arg("radians");
                (
                    vec!["radians"],
                    vec![
                        cond(
                            eq(flip(blue), json!(1)),
                            vec![
                                cond(lt(r(), json!(0)), vec![ret(single(add(r(), json!(PI))))]),
                                ret(single(sub(r(), json!(PI)))),
                            ],
                        ),
                        ret(r()),
                    ],
                )
            }
            "bearing" => {
                let base = || div(mul(math("atan", div(y(), x())), json!(PI)), json!(180));
                (
                    vec!["x", "y"],
                    vec![
                        cond(
                            eq(x(), json!(0)),
                            vec![
                                cond(gt(y(), json!(0)), vec![ret(json!(PI / 2.0))]),
                                cond(lt(y(), json!(0)), vec![ret(json!(-PI / 2.0))]),
                                ret(json!(0)),
                            ],
                        ),
                        cond(
                            lt(x(), json!(0)),
                            vec![
                                cond(lt(y(), json!(0)), vec![ret(sub(base(), json!(PI)))]),
                                ret(add(base(), json!(PI))),
                            ],
                        ),
                        ret(base()),
                    ],
                )
            }
            "degrees to" => (
                vec!["target"],
                vec![ret(call(
                    "steering angle",
                    vec![arg("target"), position("player-1", false), yaw(ours())],
                ))],
            ),
            "steering angle" => {
                let d = |axis: &str| sub(comp(arg("target"), axis), comp(arg("location"), axis));
                (
                    vec!["target", "location", "yaw"],
                    vec![
                        set(
                            "correction",
                            sub(
                                sub(json!(PI), call("bearing", vec![d("x"), d("y")])),
                                arg("yaw"),
                            ),
                        ),
                        cond(
                            gt(delta(), json!(PI)),
                            vec![ret(deg(sub(delta(), json!(2.0 * PI))))],
                        ),
                        cond(
                            lt(delta(), json!(-PI)),
                            vec![ret(deg(add(delta(), json!(2.0 * PI))))],
                        ),
                        ret(deg(delta())),
                    ],
                )
            }
            "next packet" => (
                vec!["last frame"],
                vec![block(
                    "control_wait_until",
                    json!({"CONDITION":not(eq(local("frame"),arg("last frame")))}),
                )],
            ),
            "wait seconds" => (
                vec!["seconds"],
                vec![call("delay from", vec![millis(), arg("seconds")])],
            ),
            "delay from" => (
                vec!["start", "seconds"],
                vec![
                    tick(),
                    block(
                        "control_repeat_until",
                        json!({"CONDITION":not(lt(sub(millis(),arg("start")),mul(arg("seconds"),json!(1000)))),"SUBSTACK":stack(vec![tick()])}),
                    ),
                ],
            ),
            _ => bail!("unknown helper {name}"),
        };
        g.define(&name, &params, body)?;
    }
    Ok(())
}
