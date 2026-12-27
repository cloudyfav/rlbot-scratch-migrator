use crate::{
    blocks::*,
    helpers::*,
    sprites::{self, Sprites},
};
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde_json::{json, Value as V};
use std::collections::HashSet;

fn receive(key: &str) -> V {
    let mut b = block("event_whenbroadcastreceived", json!({}));
    b["fields"]["BROADCAST_OPTION"] = json!([format!("v4 · {key}"), format!("v4.msg.{key}")]);
    b
}
fn send(key: &str) -> V {
    block(
        "event_broadcast",
        json!({"BROADCAST_INPUT":raw(json!([1,[11,format!("v4 · {key}"),format!("v4.msg.{key}")]]))}),
    )
}
fn packet_event(b: &V) -> bool {
    b["opcode"] == "event_whenbroadcastreceived"
        && b["fields"]["BROADCAST_OPTION"][0]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("New RLBot Data"))
}
fn stage(g: &mut Builder, sprites: &Sprites, packet_message: Option<&V>) -> Result<()> {
    ensure!(
        g.t["broadcasts"].get("v4.msg.start").is_none(),
        "reserved start broadcast"
    );
    g.t["broadcasts"]["v4.msg.start"] = json!("v4 · start");
    let mut start = vec![block("event_whenflagclicked", json!({}))];
    start.extend(sprites.initialize());
    start.extend([
        set("started", json!(0)),
        set("frame", json!(-1)),
        sw("connect", json!({"PORT":23239})),
        sw("initComplete", json!({})),
        sw("waitDisconnect", json!({})),
        stop_all(),
    ]);
    g.top(start, 620 + 340 * sprites.names().len() as i64);
    let mut on_packet = vec![
        sw("onTick", json!({})),
        sw("sendController", json!({})),
        set("frame", frame()),
        cond(
            eq(local("started"), json!(0)),
            vec![set("started", json!(1)), send("start")],
        ),
    ];
    if let Some(message) = packet_message {
        on_packet.push(block("control_repeat", json!({"TIMES":2})));
        on_packet.push(block(
            "event_broadcast",
            json!({"BROADCAST_INPUT":raw(json!([1,[11,message[0],message[1]]]))}),
        ));
    }
    g.top(on_packet, if packet_message.is_some() { 850 } else { 650 });
    Ok(())
}
fn stop_all() -> V {
    let mut b = field(block("control_stop", json!({})), "STOP_OPTION", "all");
    b["mutation"] = json!({"tagName":"mutation","children":[],"hasnext":"false"});
    b
}
pub const BACKDROP: &str = "d156f257eca66bc690dcaf88229cfd4c";

fn strip_visuals(t: &mut V, preserve_motion: bool) -> Result<()> {
    let bs = t["blocks"].as_object_mut().context("missing block map")?;
    let ids: Vec<_> = bs
        .iter()
        .filter(|(_, b)| {
            if preserve_motion
                && b["opcode"]
                    .as_str()
                    .is_some_and(|op| op.starts_with("motion_"))
            {
                return false;
            }
            matches!(
                b["opcode"].as_str(),
                Some(
                    "looks_say"
                        | "looks_think"
                        | "looks_show"
                        | "looks_hide"
                        | "motion_gotovector"
                        | "motion_gotoxy"
                        | "motion_pointindirection"
                        | "motion_setx"
                        | "motion_sety"
                        | "data_showvariable"
                        | "data_hidevariable"
                        | "data_showlist"
                        | "data_hidelist"
                )
            ) || b["opcode"]
                .as_str()
                .is_some_and(|op| op.starts_with("pen_"))
        })
        .map(|(id, _)| id.clone())
        .collect();
    for id in ids {
        let Some(node) = bs.shift_remove(&id) else {
            continue;
        };
        let next = node["next"].clone();
        if let Some(k) = next.as_str() {
            let n = bs
                .get_mut(k)
                .context("missing command after visual block")?;
            n["parent"] = node["parent"].clone();
            if node["parent"].is_null() {
                n["topLevel"] = json!(true);
                n["x"] = node["x"].clone();
                n["y"] = node["y"].clone();
            }
        }
        if let Some(parent) = node["parent"].as_str() {
            let p = bs.get_mut(parent).context("missing visual block parent")?;
            if p["next"] == id {
                p["next"] = next
            } else {
                let inputs = p["inputs"].as_object_mut().context("missing branch")?;
                let key = inputs
                    .iter()
                    .find(|(_, v)| v[1] == id)
                    .context("detached visual block")?
                    .0
                    .clone();
                if next.is_null() {
                    inputs.shift_remove(&key);
                } else {
                    inputs[&key] = json!([2, next]);
                }
            }
        }
        let mut pending = vec![node];
        while let Some(b) = pending.pop() {
            for input in b["inputs"]
                .as_object()
                .context("missing visual inputs")?
                .values()
            {
                for child in input
                    .as_array()
                    .unwrap()
                    .iter()
                    .skip(1)
                    .filter_map(V::as_str)
                {
                    if let Some(sub) = bs.shift_remove(child) {
                        pending.push(sub)
                    }
                }
            }
        }
    }
    Ok(())
}

fn merge(scene: &mut V, t: &V) -> Result<()> {
    for group in ["blocks", "variables", "lists", "broadcasts", "comments"] {
        if scene[group].is_null() {
            scene[group] = json!({});
        }
        let map = scene[group].as_object_mut().context("malformed stage")?;
        if let Some(extra) = t[group].as_object() {
            for (id, value) in extra {
                ensure!(
                    !map.contains_key(id) || (group == "broadcasts" && map[id] == *value),
                    "conflicting {group} ID {id}"
                );
                map.insert(id.clone(), value.clone());
            }
        }
    }
    Ok(())
}

fn stage_only(d: &mut V) -> Result<Sprites> {
    let ts = d["targets"].as_array_mut().context("missing targets")?;
    let needed = sprites::referenced(ts)?;
    let mut sprites = Sprites::default();
    sprites.targets = ts
        .iter()
        .filter(|t| t["isStage"] != true)
        .filter_map(|t| t["name"].as_str().map(String::from))
        .collect();
    let mut scene = ts
        .iter()
        .find(|t| t["isStage"] == true)
        .context("missing stage")?
        .clone();
    strip_visuals(&mut scene, false)?;
    let original = if needed.is_empty() {
        None
    } else {
        Some(std::mem::replace(&mut scene["blocks"], json!({})))
    };
    let mut active = ts
        .iter()
        .enumerate()
        .filter(|(_, t)| t["isStage"] != true)
        .collect::<Vec<_>>();
    active.sort_by_key(|(index, t)| {
        std::cmp::Reverse(t["layerOrder"].as_u64().unwrap_or(*index as u64))
    });
    for (_, t) in active {
        let name = t["name"].as_str().context("missing sprite name")?;
        let custom = needed.contains(name);
        if name == "player-1" || custom {
            let mut item = t.clone();
            strip_visuals(&mut item, custom)?;
            if custom {
                sprites.register(&mut item)?;
            }
            merge(&mut scene, &item)?;
        } else if name == "ball" {
            ensure!(
                !t["blocks"].as_object().unwrap().values().any(|b| matches!(
                    b["opcode"].as_str(),
                    Some(
                        "data_setvariableto"
                            | "data_changevariableby"
                            | "data_addtolist"
                            | "data_replaceitemoflist"
                            | "event_broadcast"
                            | "event_broadcastandwait"
                    )
                )),
                "{name} has extra logic that may affect the bot, cannot discard safely"
            );
        }
    }
    if let Some(original) = original {
        merge(&mut scene, &json!({"blocks":original}))?;
    }
    let mut comments = scene["comments"].take();
    comments.as_object_mut().unwrap().retain(|_, v| {
        v["blockId"].is_null()
            || v["blockId"]
                .as_str()
                .is_some_and(|k| scene["blocks"].get(k).is_some())
    });
    scene["comments"] = comments;
    scene["name"] = json!("Stage");
    scene["currentCostume"] = json!(0);
    scene["costumes"] = json!([{"assetId":BACKDROP,"md5ext":format!("{BACKDROP}.svg"),"name":"Blank","dataFormat":"svg","bitmapResolution":1,"rotationCenterX":240,"rotationCenterY":180}]);
    scene["sounds"] = json!([]);
    for k in ["rlbotType", "rlbotIndex"] {
        scene.as_object_mut().unwrap().shift_remove(k);
    }
    *ts = vec![scene];
    d["monitors"] = json!([]);
    Ok(sprites)
}
fn object(
    sprites: &Sprites,
    src: &V,
    b: &V,
    key: &str,
    discard: &mut HashSet<String>,
) -> Result<String> {
    let id = b["inputs"][key][1]
        .as_str()
        .context("dynamic object selector unsupported")?;
    let obj = src[id]["fields"][key][0]
        .as_str()
        .context("unsupported object selector")?;
    ensure!(
        sprites::packet(obj) || sprites.has(obj),
        "missing or unsupported sprite {obj} for {key}"
    );
    discard.insert(id.to_owned());
    Ok(obj.to_owned())
}
fn selector(b: &V, key: &str, discard: &mut HashSet<String>) -> Result<V> {
    let input = &b["inputs"][key];
    ensure!(!input[1].is_null(), "missing {key} input");
    if let Some(shadow) = input[2].as_str() {
        discard.insert(shadow.to_string());
    }
    if input[1].is_string() || matches!(input[1][0].as_i64(), Some(12 | 13)) {
        Ok(raw(json!([3, input[1], [10, ""]])))
    } else {
        Ok(raw(json!([1, input[1]])))
    }
}
fn vector_op(op: &str) -> bool {
    matches!(
        op,
        "operator_vec_constructor"
            | "operator_vec_fromstring"
            | "operator_vec_add"
            | "operator_vec_subtract"
            | "operator_vec_scaled"
            | "operator_vec_normalized"
            | "sensing_rlbot_location"
            | "sensing_rlbot_velocity"
            | "sensing_vectorof"
    )
}
fn controller(op: &str) -> Option<&'static str> {
    Some(match op {
        "motion_setthrottle" => "setThrottle",
        "motion_setsteer" => "setSteer",
        "motion_setpitch" => "setPitch",
        "motion_setyaw" => "setYaw",
        "motion_setroll" => "setRoll",
        "motion_setboost" => "setBoost",
        "motion_sethandbrake" => "setHandbrake",
        "motion_setjump" => "setJump",
        _ => return None,
    })
}
fn timed_loop(src: &V, b: &V) -> bool {
    if b["opcode"] == "control_forever" {
        return true;
    }
    let mut next = &b["inputs"]["SUBSTACK"][1];
    while let Some(k) = next.as_str() {
        let op = src[k]["opcode"].as_str().unwrap_or("");
        if controller(op).is_some() {
            return true;
        }
        next = &src[k]["next"];
    }
    false
}
fn append_step(g: &mut Builder, id: &str, node: V) -> Result<()> {
    let bs = &g.t["blocks"];
    let mut last = id.to_string();
    let mut next = &bs[id]["inputs"]["SUBSTACK"][1];
    while let Some(s) = next.as_str() {
        last = s.to_string();
        next = &bs[s]["next"];
    }
    let step = g.chain(&[node], json!(last));
    if last == id {
        g.t["blocks"][id]["inputs"]["SUBSTACK"] = json!([2, step])
    } else {
        g.t["blocks"][last]["next"] = json!(step)
    }
    Ok(())
}
fn mark_writes<'a>(
    src: &'a V,
    mut next: Option<&'a str>,
    mut marked: bool,
    writes: &mut Vec<String>,
    depth: usize,
) -> Result<bool> {
    ensure!(depth < 256, "script nesting exceeds 255 levels");
    while let Some(id) = next {
        let b = &src[id];
        next = b["next"].as_str();
        let op = b["opcode"].as_str().unwrap_or("");
        let branch = |name: &str| b["inputs"][name][1].as_str();
        match op {
            "control_if" | "control_if_else" => {
                let yes = mark_writes(src, branch("SUBSTACK"), marked, writes, depth + 1)?;
                let no = mark_writes(src, branch("SUBSTACK2"), marked, writes, depth + 1)?;
                marked = yes && no;
            }
            "control_repeat"
            | "control_repeat_until"
            | "control_forever"
            | "control_while"
            | "control_for_each" => {
                mark_writes(src, branch("SUBSTACK"), false, writes, depth + 1)?;
                marked = false;
            }
            _ if controller(op).is_some() && !marked => {
                let following = next.and_then(|k| src[k]["opcode"].as_str()).unwrap_or("");
                if controller(following).is_none() && following != "control_wait" {
                    writes.push(id.to_owned());
                    marked = true;
                }
            }
            _ if op.starts_with("control_")
                || op.starts_with("procedures_")
                || op.starts_with("event_") =>
            {
                marked = false
            }
            _ => {}
        }
    }
    Ok(marked)
}
fn convert_stage(t: &mut V, blue: bool, sprites: &Sprites) -> Result<usize> {
    let src = t["blocks"].clone();
    let needs_marker = src.as_object().unwrap().values().any(|b| {
        b["opcode"] == "control_wait"
            || matches!(
                b["opcode"].as_str(),
                Some("control_repeat" | "control_repeat_until")
            ) && timed_loop(&src, b)
    });
    let mut writes = Vec::new();
    if needs_marker {
        for (id, b) in src.as_object().unwrap() {
            if b.is_object() && b["parent"].is_null() {
                mark_writes(&src, Some(id), false, &mut writes, 0)?;
            }
        }
    }
    let needs_marker = !writes.is_empty();
    let mut eager = HashSet::new();
    for v in src
        .as_object()
        .unwrap()
        .values()
        .filter(|v| v["opcode"] == "operator_random")
    {
        let mut cur = v;
        let mut visited = HashSet::new();
        while let Some(p) = cur["parent"].as_str() {
            ensure!(visited.insert(p), "cyclic parent");
            cur = &src[p];
            if matches!(cur["opcode"].as_str(), Some("operator_and" | "operator_or")) {
                eager.insert(p.to_string());
            }
        }
    }
    let mut g = Builder::new(t, 0)?;
    let mut discard = HashSet::<String>::new();
    let message = src
        .as_object()
        .unwrap()
        .values()
        .find(|b| packet_event(b) && sprites.names().len() > 0)
        .map(|b| &b["fields"]["BROADCAST_OPTION"]);
    stage(&mut g, sprites, message)?;
    for (id, b) in src.as_object().unwrap() {
        let Some(op) = b["opcode"].as_str() else {
            continue;
        };
        let input = |k: &str, default: V| {
            let v = &b["inputs"][k];
            if v[1].is_null() {
                default
            } else {
                raw(v.clone())
            }
        };
        let num = |k: &str| input(k, json!(0));
        let vec = |k: &str| input(k, json!("[0,0,0]"));

        let owner = sprites.owner(id);
        let source = owner.unwrap_or("player-1");
        let new = match op {
            "event_whenflagclicked" => receive("start"),
            "event_whenbroadcastreceived" if packet_event(b) && message.is_none() => {
                sw("onTick", json!({}))
            }
            "control_forever" | "control_repeat_until" | "control_repeat" => {
                if timed_loop(&src, b) {
                    append_step(
                        &mut g,
                        id,
                        if needs_marker && owner.is_none() {
                            cond(eq(local("last input"), local("frame")), vec![tick()])
                        } else {
                            tick()
                        },
                    )?
                }
                if op == "control_repeat" {
                    if let Some(k) = b["inputs"]["TIMES"][1].as_str() {
                        let r = &src[k];
                        if r["opcode"] == "operator_random" {
                            ensure!(
                                ["FROM", "TO"].iter().all(|n| r["inputs"][n][1].is_array()),
                                "unsupported computed random range"
                            );
                            let sample = block(
                                "operator_random",
                                json!({"FROM":raw(r["inputs"]["FROM"].clone()),"TO":raw(r["inputs"]["TO"].clone())}),
                            );
                            append_step(&mut g, id, set("repeat sample", sample))?;
                        }
                    }
                }
                continue;
            }
            "math_number_slider" | "math_boolean" => {
                if !b["parent"].is_null() {
                    continue;
                }
                if op == "math_boolean" {
                    truth(&b["fields"]["BIT"][0])
                } else {
                    add(b["fields"]["NUM"][0].clone(), json!(0))
                }
            }
            "control_wait" => call("wait seconds", vec![num("DURATION")]),
            "motion_xposition" | "motion_yposition" => comp(
                sprites::location(source, false),
                if op == "motion_xposition" { "x" } else { "y" },
            ),
            "motion_direction" => sprites::facing(source)?,
            "motion_goto_menu" | "motion_pointtowards_menu" if owner.is_some() => continue,
            _ if owner.is_some() && op.starts_with("motion_") => {
                let key = match op {
                    "motion_goto" => Some("TO"),
                    "motion_pointtowards" => Some("TOWARDS"),
                    _ => None,
                };
                let other = key
                    .map(|k| object(sprites, &src, b, k, &mut discard))
                    .transpose()?;
                sprites::motion(source, op, b, other.as_deref())
                    .with_context(|| format!("in {source}, block {id}"))?
            }
            "sensing_distanceto" if sprites::name_of(&src, b, "DISTANCETOMENU").is_none() => call(
                "distance to",
                vec![
                    selector(b, "DISTANCETOMENU", &mut discard)?,
                    sprites::location(source, false),
                ],
            ),
            "sensing_distanceto" => {
                let obj = object(sprites, &src, b, "DISTANCETOMENU", &mut discard)?;
                call(
                    "distance XY",
                    vec![
                        sprites::location(source, false),
                        sprites::location(&obj, false),
                    ],
                )
            }
            "sensing_of" => {
                let obj = object(sprites, &src, b, "OBJECT", &mut discard)?;
                match b["fields"]["PROPERTY"][0].as_str() {
                    Some("x position") => sprites::coordinate(&obj, "x"),
                    Some("y position") => sprites::coordinate(&obj, "y"),
                    Some("direction") => sprites::facing(&obj)?,
                    Some(prop) if sprites.has(&obj) => sprites.property(&obj, prop)?,
                    _ => bail!("unsupported object property in {id}"),
                }
            }
            "sensing_vectorof" => {
                let prop = b["fields"]["PROPERTY"][0].as_str().unwrap_or("");
                ensure!(
                    matches!(prop, "3D location" | "3D velocity"),
                    "unknown vector property {prop}"
                );
                let velocity = prop == "3D velocity";
                if let Some(target) = sprites::name_of(&src, b, "OBJECT") {
                    discard.insert(b["inputs"]["OBJECT"][1].as_str().unwrap().to_string());
                    if sprites::packet(target) || sprites.has(target) {
                        sprites::location(target, velocity)
                    } else {
                        eprintln!(
                            "No sprite named {target} for block {id}. Using the v4 zero vector."
                        );
                        sprites::zero()
                    }
                } else {
                    call(
                        if velocity {
                            "velocity of"
                        } else {
                            "location of"
                        },
                        vec![selector(b, "OBJECT", &mut discard)?],
                    )
                }
            }
            "sensing_rlbot_location" | "sensing_rlbot_velocity" => {
                sprites::location(source, op.ends_with("velocity"))
            }
            "sensing_rlbot_pitch"
            | "sensing_rlbot_roll"
            | "sensing_rlbot_boost"
            | "sensing_rlbot_defending_side"
                if owner.is_some() =>
            {
                add(json!(0), json!(0))
            }
            "sensing_rlbot_degreesto" if owner.is_some() => mul(json!(0), comp(vec("VEC"), "x")),
            "sensing_rlbot_pitch" => angle(ours(), "pitch"),
            "sensing_rlbot_roll" => angle(ours(), "roll"),
            "sensing_rlbot_boost" => {
                block("operator_round", json!({"NUM":player(ours(), "boost")}))
            }
            "sensing_rlbot_defending_side" => side(ours(), blue),
            "sensing_rlbot_degreesto" => call("degrees to", vec![vec("VEC")]),
            "operator_vec_constructor" => {
                call("vector", vec![num("NUM1"), num("NUM2"), num("NUM3")])
            }
            "operator_vec_fromstring" => call("read vector", vec![input("STRING", json!(""))]),
            "operator_vec_xval" | "operator_vec_yval" | "operator_vec_zval" => {
                comp(vec("VEC"), &op[13..14])
            }
            "operator_vec_add" | "operator_vec_subtract" => sw(
                if op.ends_with("add") {
                    "vectorAdd"
                } else {
                    "vectorSub"
                },
                json!({"A":vec("VEC1"),"B":vec("VEC2")}),
            ),
            "operator_vec_scaled" => sw(
                "vectorScale",
                json!({"A":vec("VEC"),"S":add(num("NUM"),json!(0))}),
            ),
            "operator_vec_magnitude" => call("magnitude", vec![vec("VEC")]),
            "operator_vec_normalized" => call("normalize", vec![vec("VEC")]),
            "operator_and" | "operator_or" if eager.contains(id) => call(
                if op == "operator_and" {
                    "both"
                } else {
                    "either"
                },
                vec![num("OPERAND1"), num("OPERAND2")],
            ),
            "operator_clamp" => call("clamp", vec![num("VALUE"), num("MIN"), num("MAX")]),
            "data_setvariableto"
                if b["inputs"]["VALUE"][1]
                    .as_str()
                    .is_some_and(|k| vector_op(src[k]["opcode"].as_str().unwrap_or(""))) =>
            {
                let mut copy = block(op, json!({"VALUE":capture(num("VALUE"))}));
                copy["fields"] = b["fields"].clone();
                copy
            }
            _ if controller(op).is_some() => {
                let key = if matches!(
                    op,
                    "motion_setjump" | "motion_setboost" | "motion_sethandbrake"
                ) {
                    "BIT"
                } else {
                    "NUM"
                };
                let data = &b["inputs"][key];
                let mut value = input(key, json!(0));
                for (j, key_id) in [1, 2]
                    .into_iter()
                    .filter_map(|j| data[j].as_str().map(|k| (j, k)))
                {
                    let node = &src[key_id];
                    let op = node["opcode"].as_str().unwrap_or("");
                    if matches!(op, "math_number_slider" | "math_boolean") {
                        discard.insert(key_id.to_string());
                        if j == 1 {
                            value = if key == "BIT" {
                                truth(&node["fields"]["BIT"][0])
                            } else {
                                node["fields"]["NUM"][0].clone()
                            }
                        } else if key == "NUM" {
                            value = raw(json!([3, data[1], [4, node["fields"]["NUM"][0]]]))
                        }
                    }
                }
                let arg = if key == "NUM" {
                    call("clamp", vec![value, json!(-1), json!(1)])
                } else if value["raw"].is_array() {
                    let actual = &value["raw"][1];
                    let raw_input = raw(json!([2, actual]));
                    if actual.as_str().is_some_and(|k| {
                        matches!(
                            src[k]["opcode"].as_str(),
                            Some(
                                "operator_and"
                                    | "operator_or"
                                    | "operator_lt"
                                    | "operator_gt"
                                    | "operator_equals"
                                    | "operator_not"
                                    | "argument_reporter_boolean"
                                    | "operator_contains"
                            )
                        )
                    }) {
                        raw_input
                    } else {
                        not(not(raw_input))
                    }
                } else if value.is_number() {
                    truth(&value)
                } else {
                    value
                };
                sw(controller(op).unwrap(), json!({"VALUE":arg}))
            }
            _ if op.starts_with("sensing_rlbot")
                || op.starts_with("operator_vec")
                || op.starts_with("motion_")
                || op.starts_with("looks_")
                || op.starts_with("sound_")
                || matches!(
                    op,
                    "sensing_touchingobject"
                        | "sensing_touchingcolor"
                        | "sensing_coloristouchingcolor"
                        | "control_create_clone_of"
                        | "control_start_as_clone"
                        | "control_delete_this_clone"
                        | "event_whenthisspriteclicked"
                ) =>
            {
                bail!("unsupported block {op} in Stage ({id})")
            }
            _ => continue,
        };
        g.replace(id, new);
    }
    for id in writes {
        let next = g.t["blocks"][&id]["next"].clone();
        let marker = g.chain(&[set("last input", local("frame"))], json!(id));
        g.t["blocks"][&id]["next"] = json!(marker);
        if let Some(child) = next.as_str() {
            g.t["blocks"][child]["parent"] = json!(marker);
        }
        g.t["blocks"][&marker]["next"] = next;
    }
    for id in discard {
        g.t["blocks"].as_object_mut().unwrap().shift_remove(&id);
    }
    sprites::define(&mut g, sprites)?;
    install(&mut g, blue)?;
    Ok(g.made.len())
}
fn truth(v: &V) -> V {
    sw(
        if v == true
            || v == 1
            || v.as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("true") || s == "1")
        {
            "trueValue"
        } else {
            "falseValue"
        },
        json!({}),
    )
}
fn validate(d: &V) -> Result<usize> {
    let mut total = 0;
    for t in d["targets"].as_array().context("missing targets")? {
        let bs = t["blocks"].as_object().context("invalid block map")?;
        ensure!(t["variables"].is_object(), "invalid variable map");
        ensure!(t["broadcasts"].is_object(), "invalid broadcast map");
        let mut edges = std::collections::HashMap::new();
        for (id, b) in bs {
            if b.is_array() {
                continue;
            }
            ensure!(b["opcode"].is_string(), "missing opcode {id}");
            let mut refs = vec![&b["next"]];
            for v in b["inputs"].as_object().context("invalid inputs")?.values() {
                refs.extend(v.as_array().context("invalid input")?.iter().skip(1));
            }
            for key in refs.into_iter().filter_map(V::as_str) {
                let child = bs
                    .get(key)
                    .ok_or_else(|| anyhow!("dangling block {id} -> {key}"))?;
                ensure!(
                    child["parent"] == *id
                        || (child["parent"].is_null()
                            && matches!(
                                child["opcode"].as_str(),
                                Some("math_boolean" | "math_number_slider")
                            )),
                    "broken parent on {key} from {id}"
                );
                ensure!(edges.insert(key, id).is_none(), "shared block {key}");
            }
        }
        for (id, b) in bs {
            if let Some(p) = b["parent"].as_str() {
                ensure!(
                    edges.get(id.as_str()).is_some_and(|k| k.as_str() == p),
                    "invalid parent {p} for {id}"
                );
            }
        }
        let mut seen = HashSet::new();
        for id in bs.keys() {
            let mut cur = id;
            let mut chain = HashSet::new();
            while let Some(parent) = edges.get(cur.as_str()) {
                if seen.contains(cur) {
                    break;
                }
                ensure!(chain.insert(cur), "cycle at {cur}");
                cur = parent;
            }
            seen.extend(chain);
        }
        total += bs.len();
    }
    Ok(total)
}
pub fn convert(d: &mut V, blue: bool) -> Result<V> {
    let before = validate(d)?;
    ensure!(
        d["extensionURLs"].is_null() || d["extensionURLs"].is_object(),
        "invalid extension URL map"
    );
    let exts = d["extensions"]
        .as_array_mut()
        .context("missing extensions")?;
    ensure!(!exts.iter().any(|e| e == EXT), "already migrated");
    ensure!(
        exts.iter().all(|e| matches!(
            e.as_str(),
            Some("pen" | "music" | "text2speech" | "translate" | "videoSensing" | "makeymakey")
        )),
        "unknown extension, cannot verify SWZ compatibility"
    );
    exts.retain(|e| e != "pen");
    exts.push(json!(EXT));
    d["extensionURLs"][EXT] = json!("http://localhost:8000/bundle.js");
    let ts = d["targets"].as_array_mut().unwrap();
    ensure!(
        ts.iter().any(|t| t["name"] == "player-1"),
        "no player-1 sprite"
    );
    ensure!(
        ts.iter().filter(|t| t["isStage"] == true).count() == 1,
        "expected one stage"
    );
    let sprites = stage_only(d)?;
    let defs = convert_stage(&mut d["targets"][0], blue, &sprites)?;
    let after = validate(d)?;
    Ok(
        json!({"input_blocks":before,"output_blocks":after,"helpers":defs,"pretend_blue_team":blue,"extension":EXT}),
    )
}
