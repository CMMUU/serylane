//! Exercise the independent executable without starting the owner or sending
//! a valid mutating call. No live profile, host proxy or core is involved.
use serde_json::{json, Value};
use serylane_lib::{
    mcp_contract::{Call, Reply},
    mcp_transport::{read_frame, write_frame},
};
use std::io::Write;
use std::process::{Command, Stdio};
use tokio::io::BufReader;
use uuid::Uuid;

#[test]
fn stdio_initializes_lists_all_contracts_and_rejects_arbitrary_invoke() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_serylane-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for request in [
            json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{}}),
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","clientInfo":{"name":"integration fixture","version":"1"},"capabilities":{}}}),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"serylane_proxy_start","arguments":{"confirmed":true}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"execute_shell","arguments":{"cmd":"not executed"}}}),
        ] {
            writeln!(stdin, "{request}").unwrap();
        }
    }
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    assert!(result.stderr.is_empty());
    let lines = String::from_utf8(result.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(lines.len(), 6);
    assert_eq!(lines[0]["error"]["code"], -32602);
    let lines = &lines[1..];
    assert_eq!(lines[1]["error"]["code"], -32002);
    assert_eq!(lines[4]["error"]["code"], -32602);
    assert_eq!(lines[0]["result"]["serverInfo"]["name"], "serylane-mcp");
    let tools = lines[2]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 32);
    assert!(tools
        .iter()
        .all(|t| t["inputSchema"]["additionalProperties"] == false
            && t["outputSchema"]["anyOf"]
                .as_array()
                .is_some_and(|branches| branches
                    .iter()
                    .all(|b| b["additionalProperties"] == false))));
    let line = &lines[3];
    assert_eq!(line["result"]["isError"], true);
    assert_eq!(line["result"]["structuredContent"]["code"], "INVALID_INPUT");
}

#[tokio::test]
async fn isolated_fake_adapter_frame_contract_is_pending_not_effective() {
    let (client, server) = tokio::io::duplex(8192);
    let mut client = BufReader::new(client);
    let mut server = BufReader::new(server);
    let id = Uuid::new_v4();
    let fake = tokio::spawn(async move {
        let frame = read_frame(&mut server).await.unwrap().unwrap();
        let call: Call = serde_json::from_slice(&frame).unwrap();
        assert_eq!(call.name, "serylane_proxy_stop");
        assert_eq!(call.request_id(), id);
        write_frame(
            server.get_mut(),
            &Reply::success(
                id,
                json!({"phase":"accepted","terminal":false,"canCancel":false}),
                "pending",
            ),
        )
        .await
        .unwrap();
    });
    let call = Call {
        name: "serylane_proxy_stop".into(),
        arguments: json!({"requestId":id,"expectedState":"fixture","approvalRef":"fixture-approved"}),
    };
    write_frame(client.get_mut(), &call).await.unwrap();
    let frame = read_frame(&mut client).await.unwrap().unwrap();
    let reply: Reply = serde_json::from_slice(&frame).unwrap();
    assert_eq!(reply.payload["verification"], "pending");
    assert_eq!(reply.payload["operationId"], id.to_string());
    assert!(read_frame(&mut client).await.unwrap().is_none());
    fake.await.unwrap();
}
