//! Exercise the public transport and real Sue runtime in separate processes.
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdout, Command, Stdio},
};

struct Client {
    child: Child,
    output: BufReader<ChildStdout>,
    id: u32,
}

impl Client {
    fn start(folder: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_sue-cli"))
            .arg("mcp")
            .arg("--workspace")
            .arg(folder)
            .arg("--cpu")
            .env("SUE_THREADS", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("launch Sue MCP");
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut c = Self {
            child,
            output,
            id: 0,
        };
        let init=c.rpc("initialize",json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"integration","version":"1"}}));
        assert_eq!(init["protocolVersion"], "2025-11-25");
        writeln!(
            c.child.stdin.as_mut().unwrap(),
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )
        .unwrap();
        c
    }
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let message = json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params});
        writeln!(self.child.stdin.as_mut().unwrap(), "{message}").unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let mut reply: Value =
            serde_json::from_str(&line).unwrap_or_else(|e| panic!("MCP stdout {line:?} {e}"));
        assert_eq!(reply["id"], self.id);
        assert!(reply.get("error").is_none(), "{reply}");
        reply["result"].take()
    }
    fn raw(&mut self, name: &str, args: Value) -> Value {
        self.rpc("tools/call", json!({"name":name,"arguments":args}))
    }
    fn call(&mut self, name: &str, args: Value) -> Value {
        let result = self.raw(name, args);
        let text = result["content"][0]["text"].as_str().unwrap();
        assert_ne!(result["isError"], true, "{name} failed: {text}");
        serde_json::from_str(text).unwrap()
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.child.stdin.take();
        let status = self.child.wait().unwrap();
        if !std::thread::panicking() {
            assert!(status.success());
        }
    }
}

#[test]
fn stdio_creates_keys_and_reopens_a_world_without_overwriting_files() {
    let dir = std::env::temp_dir().join(format!("sue-mcp-check-{}", sue_core::EntityId::new()));
    fs::create_dir(&dir).unwrap();
    {
        let mut c = Client::start(&dir);
        let tools = c.rpc("tools/list", json!({}));
        assert!(
            tools["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["name"] == "sue_world")
        );
        let catalog = c.call("sue_catalog", json!({"query":"layer.new.world"}));
        assert!(
            catalog["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["id"] == "layer.new.world"),
            "{catalog}"
        );
        let templates = c.call("sue_catalog", json!({"kind":"templates","query":"world"}));
        assert!(templates["total"].as_u64().unwrap() > 0, "{templates}");
        let new = c.call(
            "sue_canvas",
            json!({"action":"new","width":240,"height":160,"name":"Bird"}),
        );
        assert_eq!(new["size"], json!([240, 160]));
        c.call(
            "sue_canvas",
            json!({"action":"timeline","frames":24,"fps":12}),
        );
        c.call("sue_world", json!({"action":"new_camera"}));
        let plane = c.call("sue_world", json!({"action":"new_plane","name":"Wing"}));
        let layer = plane["member"].as_str().unwrap();
        let brush=c.call("sue_ink",json!({"layer":layer,"size":12,"color":"#1045cc","points":[[35,60,0.4],[120,84,1.0],[160,42,0.7]]}));
        assert_eq!(brush["changed"], true);
        assert_eq!(
            c.raw(
                "sue_world",
                json!({"action":"new_plane","if_revision":new["revision"]})
            )["isError"],
            true
        );
        c.call("sue_batch",json!({"steps":[
           {"tool":"sue_world","arguments":{"action":"key_camera","frame":0,"yaw":0}},
           {"tool":"sue_world","arguments":{"action":"key_camera","frame":12,"yaw":20}},
           {"tool":"sue_world","arguments":{"action":"key_placement","frame":0,"member":layer,"x":0}},
           {"tool":"sue_world","arguments":{"action":"key_placement","frame":12,"member":layer,"x":0.75}}
        ]}));
        let mid = c.call("sue_world", json!({"action":"list","frame":6}));
        let yaw = mid["view"]["yaw"].as_f64().unwrap();
        assert!(yaw > 0. && yaw < 20., "{mid}");
        let cel = c.call(
            "sue_world",
            json!({"action":"animate_plane","member":layer}),
        );
        let next = c.call(
            "sue_world",
            json!({"action":"new_cel","member":cel["member"],"frame":8}),
        );
        assert_ne!(next["cel"], cel["cel"]);
        c.call("sue_preview", json!({"frame":0,"name":"proof.png"}));
        let inline = c.raw("sue_preview", json!({"frame":6,"side":160}));
        assert_eq!(inline["content"][1]["type"], "image");
        c.call("sue_file", json!({"action":"save","name":"world.sue"}));
        assert_eq!(
            c.raw("sue_file", json!({"action":"save","name":"world.sue"}))["isError"],
            true
        );
        assert_eq!(
            c.raw("sue_preview", json!({"name":"../bad.png"}))["isError"],
            true
        );
    }
    {
        let mut c = Client::start(&dir);
        let state = c.call("sue_file", json!({"action":"open","name":"world.sue"}));
        assert_eq!(state["size"], json!([240, 160]), "{state}");
        c.call("sue_preview", json!({"name":"again.png","frame":0}));
        assert_eq!(
            fs::read(dir.join("proof.png")).unwrap(),
            fs::read(dir.join("again.png")).unwrap()
        );
    }
    fs::remove_dir_all(dir).unwrap();
}
