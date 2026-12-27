use anyhow::{bail, ensure, Result};
use serde_json::{json, Value as V};
use std::collections::BTreeSet;
pub const EXT: &str = "rlbotv5pluginv0";

pub fn block(op: &str, inputs: V) -> V {
    json!({"opcode":op,"inputs":inputs,"fields":{},"shadow":false,"topLevel":false,"next":null,"parent":null})
}
pub fn sw(op: &str, inputs: V) -> V {
    block(&format!("{EXT}_{op}"), inputs)
}
pub fn field(mut b: V, key: &str, v: &str) -> V {
    b["fields"][key] = json!([v, null]);
    b
}
pub fn raw(v: V) -> V {
    json!({"raw":v})
}
pub fn stack(v: Vec<V>) -> V {
    json!({"stack":v})
}
pub fn arg(n: &str) -> V {
    field(
        block("argument_reporter_string_number", json!({})),
        "VALUE",
        n,
    )
}
pub fn local(n: &str) -> V {
    raw(json!([
        3,
        [12, format!("v4 · {n}"), format!("v4.{n}")],
        [10, ""]
    ]))
}
pub fn set(n: &str, val: V) -> V {
    let mut b = block("data_setvariableto", json!({"VALUE":val}));
    b["fields"]["VARIABLE"] = json!([format!("v4 · {n}"), format!("v4.{n}")]);
    b
}
pub fn ret(v: V) -> V {
    block("procedures_return", json!({"VALUE":v}))
}
pub fn cond(test: V, body: Vec<V>) -> V {
    block(
        "control_if",
        json!({"CONDITION":test,"SUBSTACK":stack(body)}),
    )
}
pub fn math(op: &str, a: V) -> V {
    field(block("operator_mathop", json!({"NUM":a})), "OPERATOR", op)
}
pub fn bin(op: &str, a: V, b: V) -> V {
    let (x, y) = match op {
        "join" | "contains" => ("STRING1", "STRING2"),
        "lt" | "gt" | "equals" | "and" | "or" => ("OPERAND1", "OPERAND2"),
        _ => ("NUM1", "NUM2"),
    };
    block(&format!("operator_{op}"), json!({(x):a,(y):b}))
}
pub fn add(a: V, b: V) -> V {
    bin("add", a, b)
}
pub fn sub(a: V, b: V) -> V {
    bin("subtract", a, b)
}
pub fn mul(a: V, b: V) -> V {
    bin("multiply", a, b)
}
pub fn div(a: V, b: V) -> V {
    bin("divide", a, b)
}
pub fn eq(a: V, b: V) -> V {
    bin("equals", a, b)
}
pub fn lt(a: V, b: V) -> V {
    bin("lt", a, b)
}
pub fn gt(a: V, b: V) -> V {
    bin("gt", a, b)
}
pub fn not(a: V) -> V {
    block("operator_not", json!({"OPERAND":a}))
}
pub fn join(xs: Vec<V>) -> V {
    xs.into_iter().reduce(|a, b| bin("join", a, b)).unwrap()
}
pub fn comp(a: V, axis: &str) -> V {
    field(sw("getComponent", json!({"VECTOR":a})), "COMPONENT", axis)
}
pub fn rot(i: V, axis: &str) -> V {
    field(
        sw(
            "getComponentRotator",
            json!({"ROTATOR":sw("gamePacketPlayerRotation",json!({"INDEX":i}))}),
        ),
        "COMPONENT",
        axis,
    )
}
pub fn player(i: V, key: &str) -> V {
    field(
        sw("gamePacketPlayerNumber", json!({"INDEX":i})),
        "FIELD",
        key,
    )
}
pub fn ours() -> V {
    sw("gamePacketPlayerIndexOurs", json!({}))
}
pub fn frame() -> V {
    field(sw("matchInfoNumber", json!({})), "FIELD", "frame_num")
}
pub fn vector(x: V, y: V, z: V) -> V {
    join(vec![
        json!("["),
        add(x, json!(0)),
        json!(","),
        add(y, json!(0)),
        json!(","),
        add(z, json!(0)),
        json!("]"),
    ])
}

fn ids(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("arg{i}")).collect()
}
pub fn call(name: &str, args: Vec<V>) -> V {
    let mut b = block("procedures_call", json!({}));
    let keys = ids(args.len());
    let code = if name == "clamp" {
        "v4 · clamp %s min %s max %s".to_owned()
    } else {
        format!("v4 · {name}{}", " %s".repeat(args.len()))
    };
    let command =
        name.starts_with("move ") || matches!(name, "next packet" | "wait seconds" | "delay from");
    b["mutation"] = json!({"tagName":"mutation","children":[],"proccode":code,"warp":if matches!(name,"next packet"|"wait seconds"|"delay from"){"false"}else{"true"},"argumentids":json!(keys).to_string()});
    if !command {
        b["mutation"]["return"] = json!(if matches!(name, "both" | "either") {
            "2"
        } else {
            "1"
        })
    }
    for (k, v) in keys.iter().zip(args) {
        b["inputs"][k] = v
    }
    b["helper"] = json!(name);
    b
}
pub struct Builder<'a> {
    pub t: &'a mut V,
    pub prefix: String,
    pub seq: usize,
    pub x: i64,
    pub y: i64,
    pub used: BTreeSet<String>,
    pub made: BTreeSet<String>,
}
impl<'a> Builder<'a> {
    pub fn new(t: &'a mut V, i: usize) -> Result<Self> {
        let bs = t["blocks"]
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("no blocks"))?;
        let x = bs
            .values()
            .filter_map(|b| b["x"].as_f64())
            .fold(0., f64::max)
            .min(1.0e8) as i64
            + 1800;
        ensure!(
            bs.values().all(|b| !b["mutation"]["proccode"]
                .as_str()
                .unwrap_or("")
                .starts_with("v4 · ")),
            "reserved v4 procedure name"
        );
        ensure!(
            t["variables"]
                .as_object()
                .unwrap()
                .keys()
                .all(|id| !id.starts_with("v4.")),
            "reserved v4 variable ID"
        );
        Ok(Self {
            t,
            prefix: format!("v4_{i}_"),
            seq: 0,
            x,
            y: 0,
            used: BTreeSet::new(),
            made: BTreeSet::new(),
        })
    }
    pub fn id(&mut self) -> String {
        loop {
            self.seq += 1;
            let id = format!("{}{}", self.prefix, self.seq);
            if self.t["blocks"].get(&id).is_none() {
                return id;
            }
        }
    }
    fn variable_id(&self, id: &str) -> String {
        if id.starts_with("v4.") && id != "v4.frame" {
            format!("{}{id}", self.prefix)
        } else {
            id.to_string()
        }
    }
    pub fn render(&mut self, mut b: V, id: &str, parent: V) -> V {
        b["parent"] = parent;
        if let Some(name) = b.as_object_mut().unwrap().remove("helper") {
            self.used.insert(name.as_str().unwrap().to_string());
        }
        if let Some(k) = b["fields"]["VARIABLE"][1].as_str() {
            if k.starts_with("v4.") {
                let key = self.variable_id(k);
                b["fields"]["VARIABLE"][1] = json!(key);
                if self.t["variables"].get(&key).is_none() {
                    self.t["variables"][&key] = json!([b["fields"]["VARIABLE"][0], 0])
                }
            }
        }
        let op = b["opcode"].as_str().unwrap().to_string();
        for (k, v) in b["inputs"].as_object_mut().unwrap() {
            let a = v.take();
            let boolean = matches!(k.as_str(), "CONDITION" | "OPERAND")
                || matches!(op.as_str(), "operator_and" | "operator_or")
                || matches!(
                    op.strip_prefix("rlbotv5pluginv0_"),
                    Some("setJump" | "setBoost" | "setHandbrake")
                );
            let num = matches!(
                k.as_str(),
                "NUM"
                    | "NUM1"
                    | "NUM2"
                    | "INDEX"
                    | "PORT"
                    | "S"
                    | "X"
                    | "Y"
                    | "DIRECTION"
                    | "TIMES"
                    | "DURATION"
            ) || k == "VALUE" && op.starts_with(EXT);
            let typ = if num { 4 } else { 10 };
            *v = if !a["raw"].is_null() {
                let mut input = a["raw"].clone();
                if input[1][0] == 12 {
                    if let Some(k) = input[1][2].as_str() {
                        input[1][2] = json!(self.variable_id(k));
                    }
                }
                for r in input
                    .as_array()
                    .unwrap()
                    .iter()
                    .skip(1)
                    .filter_map(V::as_str)
                {
                    self.t["blocks"][r]["parent"] = json!(id);
                }
                if boolean && input[1].is_string() {
                    input = json!([2, input[1]])
                }
                input
            } else if let Some(nodes) = a["stack"].as_array() {
                json!([2, self.chain(nodes, json!(id))])
            } else if a.is_object() {
                let child = self.id();
                let entry = self.render(a, &child, json!(id));
                let shadow = entry["shadow"] == true;
                self.t["blocks"][&child] = entry;
                if shadow {
                    json!([1, child])
                } else if boolean {
                    json!([2, child])
                } else {
                    json!([3, child, [typ, if num { "0" } else { "" }]])
                }
            } else {
                let s = a
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(|| a.to_string());
                json!([1, [typ, s]])
            };
        }
        b
    }
    pub fn chain(&mut self, nodes: &[V], mut parent: V) -> String {
        let mut first = String::new();
        let mut last = String::new();
        for node in nodes {
            let id = self.id();
            let b = self.render(node.clone(), &id, parent);
            self.t["blocks"][&id] = b;
            if first.is_empty() {
                first = id.clone()
            } else {
                self.t["blocks"][&last]["next"] = json!(id)
            }
            parent = json!(id);
            last = id;
        }
        first
    }
    pub fn top(&mut self, nodes: Vec<V>, height: i64) {
        let id = self.chain(&nodes, V::Null);
        let b = &mut self.t["blocks"][&id];
        b["topLevel"] = json!(true);
        b["x"] = json!(self.x);
        b["y"] = json!(self.y);
        self.y += height;
        if self.y > 4800 {
            self.y = 0;
            self.x += 3700;
        }
    }
    pub fn replace(&mut self, id: &str, b: V) {
        let old = self.t["blocks"][id].clone();
        let mut new = self.render(b, id, old["parent"].clone());
        for k in ["next", "topLevel", "x", "y", "comment"] {
            if let Some(v) = old.get(k) {
                new[k] = v.clone()
            }
        }
        self.t["blocks"][id] = new;
    }
    pub fn define(&mut self, name: &str, params: &[&str], body: Vec<V>) -> Result<()> {
        if !self.made.insert(name.to_string()) {
            bail!("duplicate helper {name}")
        }
        let mut proto = call(
            name,
            params
                .iter()
                .map(|p| {
                    let mut a = arg(p);
                    a["shadow"] = json!(true);
                    a
                })
                .collect(),
        );
        proto.as_object_mut().unwrap().remove("helper");
        proto["opcode"] = json!("procedures_prototype");
        proto["shadow"] = json!(true);
        let m = &mut proto["mutation"];
        m.as_object_mut().unwrap().remove("return");
        m["argumentnames"] = json!(params).to_string().into();
        m["argumentdefaults"] = json!(vec![""; params.len()]).to_string().into();
        let mut nodes = vec![block(
            "procedures_definition",
            json!({"custom_block":proto}),
        )];
        let height = 200
            + body
                .iter()
                .map(|b| {
                    if b["inputs"]["SUBSTACK"].is_null() {
                        85
                    } else {
                        220
                    }
                })
                .sum::<i64>();
        nodes.extend(body);
        self.top(nodes, height);
        Ok(())
    }
}
