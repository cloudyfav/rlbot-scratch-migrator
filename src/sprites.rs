use crate::{blocks::*, helpers::*};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value as V};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Default)]
pub struct Sprites {
    owners: HashMap<String, String>,
    pub targets: Vec<String>,
    properties: HashMap<(String, String), (String, String)>,
    initial: BTreeMap<String, [V; 4]>,
}

pub fn packet(name: &str) -> bool {
    name == "ball" || car(name).is_some()
}

pub fn name_of<'a>(src: &'a V, b: &V, key: &str) -> Option<&'a str> {
    let menu = &src[b["inputs"][key][1].as_str()?];
    menu["fields"][key][0].as_str()
}

pub fn referenced(ts: &[V]) -> Result<HashSet<String>> {
    let mut needed = HashSet::new();
    let mut pending = Vec::new();
    let mut candidates = HashMap::new();
    for t in ts {
        let name = t["name"].as_str().context("missing target name")?;
        if t["isStage"] == true || name == "player-1" {
            pending.push(t);
        } else if !packet(name) {
            ensure!(
                candidates.insert(name, t).is_none(),
                "ambiguous sprite {name}"
            );
        }
    }
    candidates.retain(|name, t| {
        let changes_data = t["blocks"].as_object().unwrap().values().any(|b| {
            matches!(
                b["opcode"].as_str(),
                Some(
                    "data_setvariableto"
                        | "data_changevariableby"
                        | "data_addtolist"
                        | "data_replaceitemoflist"
                        | "data_deleteoflist"
                        | "data_deletealloflist"
                        | "data_insertatlist"
                        | "event_broadcast"
                        | "event_broadcastandwait"
                )
            )
        });
        if changes_data {
            pending.push(t);
            needed.insert((*name).to_string());
        }
        !changes_data
    });
    while let Some(t) = pending.pop() {
        let src = &t["blocks"];
        for b in src.as_object().unwrap().values() {
            let key = match b["opcode"].as_str() {
                Some("sensing_vectorof" | "sensing_of") => "OBJECT",
                Some("sensing_distanceto") => "DISTANCETOMENU",
                Some("motion_goto") => "TO",
                Some("motion_pointtowards") => "TOWARDS",
                _ => continue,
            };
            if let Some(name) = name_of(src, b, key) {
                if let Some(extra) = candidates.remove(name) {
                    needed.insert(name.to_owned());
                    pending.push(extra);
                }
            } else if matches!(
                b["opcode"].as_str(),
                Some("sensing_vectorof" | "sensing_distanceto")
            ) {
                for (other, extra) in candidates.drain() {
                    needed.insert(other.to_string());
                    pending.push(extra);
                }
            }
        }
    }
    Ok(needed)
}

fn component(name: &str, axis: &str) -> String {
    format!("{name} · {axis}")
}

fn value(name: &str, axis: &str) -> V {
    local(&component(name, axis))
}

pub fn location(name: &str, velocity: bool) -> V {
    if packet(name) {
        position(name, velocity)
    } else if velocity {
        zero()
    } else {
        call(
            "vector",
            vec![value(name, "x"), value(name, "y"), value(name, "z")],
        )
    }
}

pub fn zero() -> V {
    call("vector", vec![json!(0), json!(0), json!(0)])
}

pub fn coordinate(name: &str, axis: &str) -> V {
    if packet(name) {
        comp(position(name, false), axis)
    } else {
        add(value(name, axis), json!(0))
    }
}

pub fn facing(name: &str) -> Result<V> {
    if packet(name) {
        let n = car(name).context("direction requires a player")?;
        let degrees = div(mul(yaw(index(n)), json!(180)), json!(std::f64::consts::PI));
        Ok(sub(
            bin("mod", add(degrees, json!(89)), json!(360)),
            json!(179),
        ))
    } else {
        Ok(add(value(name, "direction"), json!(0)))
    }
}

fn scoped(name: &str) -> String {
    name.replace('%', "％")
}

fn rename_ref(r: &mut V, names: &HashMap<String, String>, index: usize) {
    if let Some(n) = r[index + 1].as_str().and_then(|id| names.get(id)) {
        r[index] = json!(n);
    }
}

impl Sprites {
    pub fn register(&mut self, t: &mut V) -> Result<()> {
        let name = t["name"].as_str().unwrap().to_string();
        ensure!(
            !self.initial.keys().any(|k| scoped(k) == scoped(&name)),
            "conflicting sprite names for {name}"
        );
        let number = |key: &str, default: f64| t[key].as_f64().unwrap_or(default);
        self.initial.insert(
            name.clone(),
            [
                json!(number("x", 0.)),
                json!(number("y", 0.)),
                json!(0),
                json!(number("direction", 90.)),
            ],
        );
        let mut names = HashMap::new();
        for group in ["variables", "lists"] {
            if let Some(map) = t[group].as_object_mut() {
                for (id, v) in map {
                    let label = format!(
                        "{name} · {}",
                        v[0].as_str().context("invalid local variable")?
                    );
                    if group == "variables" {
                        self.properties.insert(
                            (name.clone(), v[0].as_str().unwrap().to_string()),
                            (id.clone(), label.clone()),
                        );
                    }
                    v[0] = json!(label);
                    names.insert(id.clone(), label);
                }
            }
        }
        for (id, b) in t["blocks"].as_object_mut().unwrap() {
            self.owners.insert(id.clone(), name.clone());
            if b.is_array() {
                rename_ref(b, &names, 1);
                continue;
            }
            if let Some(code) = b["mutation"]["proccode"].as_str() {
                b["mutation"]["proccode"] = json!(format!("{} · {code}", scoped(&name)));
            }
            if let Some(fields) = b["fields"].as_object_mut() {
                for key in ["VARIABLE", "LIST"] {
                    if let Some(r) = fields.get_mut(key) {
                        rename_ref(r, &names, 0)
                    }
                }
            }
            for input in b["inputs"].as_object_mut().unwrap().values_mut() {
                for r in input.as_array_mut().unwrap().iter_mut().skip(1) {
                    if r[0] == 12 || r[0] == 13 {
                        rename_ref(r, &names, 1)
                    }
                }
            }
        }
        Ok(())
    }

    pub fn owner(&self, id: &str) -> Option<&str> {
        self.owners.get(id).map(String::as_str)
    }

    pub fn property(&self, name: &str, prop: &str) -> Result<V> {
        let (id, label) = self
            .properties
            .get(&(name.to_string(), prop.to_string()))
            .with_context(|| format!("unsupported property {prop} of {name}"))?;
        let mut v = block("data_variable", json!({}));
        v["fields"]["VARIABLE"] = json!([label, id]);
        Ok(v)
    }

    pub fn has(&self, name: &str) -> bool {
        self.initial.contains_key(name)
    }

    pub fn initialize(&self) -> Vec<V> {
        let mut init = vec![];
        for (name, values) in &self.initial {
            for (axis, value) in ["x", "y", "z", "direction"].iter().zip(values) {
                init.push(set(&component(name, axis), value.clone()));
            }
        }
        init
    }

    pub fn names(&self) -> impl ExactSizeIterator<Item = &str> {
        self.initial.keys().map(String::as_str)
    }
}

pub fn motion(name: &str, op: &str, b: &V, other: Option<&str>) -> Result<V> {
    let input = |key: &str| -> Result<V> {
        ensure!(
            !b["inputs"][key][1].is_null(),
            "missing {key} for {op} on {name}"
        );
        Ok(raw(b["inputs"][key].clone()))
    };
    let assign = |axis: &str, v: V| set(&component(name, axis), v);
    let xy = |x: V, y: V| call(&format!("move {} to XY", scoped(name)), vec![x, y]);
    let direction = |a: V| {
        assign(
            "direction",
            sub(bin("mod", add(a, json!(179)), json!(360)), json!(179)),
        )
    };
    Ok(match op {
        "motion_gotovector" => call(
            &format!("move {} to vector", scoped(name)),
            vec![input("VEC")?],
        ),
        "motion_gotoxy" => xy(input("X")?, input("Y")?),
        "motion_goto" => {
            let target = other.context("missing destination")?;
            xy(coordinate(target, "x"), coordinate(target, "y"))
        }
        "motion_setx" => assign("x", add(input("X")?, json!(0))),
        "motion_sety" => assign("y", add(input("Y")?, json!(0))),
        "motion_changexby" => assign("x", add(value(name, "x"), input("DX")?)),
        "motion_changeyby" => assign("y", add(value(name, "y"), input("DY")?)),
        "motion_pointindirection" => direction(input("DIRECTION")?),
        "motion_turnright" => direction(add(value(name, "direction"), input("DEGREES")?)),
        "motion_turnleft" => direction(sub(value(name, "direction"), input("DEGREES")?)),
        "motion_movesteps" => call(
            &format!("move {} by steps", scoped(name)),
            vec![input("STEPS")?],
        ),
        "motion_pointtowards" => {
            let target = other.context("missing destination")?;
            let diff = |axis| sub(coordinate(target, axis), value(name, axis));
            direction(sub(
                json!(90),
                div(
                    mul(call("bearing", vec![diff("x"), diff("y")]), json!(180)),
                    json!(std::f64::consts::PI),
                ),
            ))
        }
        _ => bail!("unsupported motion {op} for custom sprite {name}"),
    })
}

pub fn define(g: &mut Builder, sprites: &Sprites) -> Result<()> {
    for key in ["location of", "velocity of", "distance to"] {
        if !g.used.contains(key) {
            continue;
        }
        let distance = key == "distance to";
        let mut body = Vec::new();
        for name in &sprites.targets {
            let v = location(name, key == "velocity of");
            let result = if distance {
                call("distance XY", vec![arg("from"), v])
            } else {
                v
            };
            body.push(cond(eq(arg("target"), json!(name)), vec![ret(result)]));
        }
        body.push(ret(if distance { json!(10000) } else { zero() }));
        let params = if distance {
            vec!["target", "from"]
        } else {
            vec!["target"]
        };
        g.define(key, &params, body)?;
    }
    for name in sprites.names() {
        let label = scoped(name);
        let assign = |axis: &str, v: V| set(&component(name, axis), v);
        let key = format!("move {label} to vector");
        if g.used.contains(&key) {
            g.define(
                &key,
                &["vector"],
                ["x", "y", "z"]
                    .iter()
                    .map(|axis| assign(axis, comp(arg("vector"), axis)))
                    .collect(),
            )?;
        }
        let key = format!("move {label} to XY");
        if g.used.contains(&key) {
            g.define(
                &key,
                &["x", "y"],
                ["x", "y"]
                    .iter()
                    .map(|axis| assign(axis, add(arg(axis), json!(0))))
                    .collect(),
            )?;
        }
        let key = format!("move {label} by steps");
        if g.used.contains(&key) {
            let step = |axis: &str, angle: V| {
                assign(
                    axis,
                    add(
                        value(name, axis),
                        mul(arg("steps"), call("sine", vec![angle])),
                    ),
                )
            };
            let heading = || value(name, "direction");
            g.define(
                &key,
                &["steps"],
                vec![step("x", heading()), step("y", sub(json!(90), heading()))],
            )?;
        }
    }
    Ok(())
}
