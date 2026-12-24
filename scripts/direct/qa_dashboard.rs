let handle = gpui::AnyWindowHandle::from(task.await.unwrap());
            cx.update(|cx| cx.activate(true));
            cx.background_executor().timer(Duration::from_millis(900)).await;
            let pass=std::env::var("QA_PASS").unwrap();
            let state=handle.update(cx, |root, window, cx| {
                let view = root.downcast::<Dashboard>().ok().unwrap();
                let state = view.read(cx).frame.state.clone();
                let active=state.rows.iter().find(|r|Some(r.id)==state.active).unwrap();
                assert_eq!(active.name, "test");
                assert_eq!(active.nodes, Some(1));
                window.refresh();
                window.draw(cx).clear(cx);
                state
            }).unwrap();
            if pass=="3" {
                assert_eq!(state.rows.len(),2);
                let first=state.rows[0].id;
                let second=state.rows[1].id;
                let test=state.active.unwrap();
                let other=state.rows.iter().find(|r|r.name=="loopback").unwrap().id;
                let actions=[Action::Move{id:first,anchor:second},Action::Refresh(other),Action::Activate(other),Action::Activate(test)];
                for op in actions{
                    handle.update(cx, |root,_,cx|{
                        root.downcast::<Dashboard>().ok().unwrap().update(cx,|v,cx|v.send(op,cx))
                    }).unwrap();
                    let mut done=false;
                    for _ in 0..300{
                        cx.background_executor().timer(Duration::from_millis(100)).await;
                        done=handle.update(cx, |root,_,cx|{
                            let view=root.downcast::<Dashboard>().ok().unwrap();
                            let v=view.read(cx);
                            if v.busy{return false}
                            let s=&v.frame.state;
                            match op {
                                Action::Move{..}=>assert_eq!(s.rows[0].id,second),
                                Action::Refresh(_)=>assert_eq!(s.rows.iter().find(|r|r.id==other).unwrap().remaining,Some(2048)),
                                Action::Activate(id)=>assert_eq!(s.active,Some(id)),
                                _=>unreachable!(),
                            }
                            true
                        }).unwrap();
                        if done {break}
                    }
                    assert!(done);
                }
                std::fs::write(std::env::var_os("QA_ORDER").unwrap(),second.to_string()).unwrap();
            }else if pass=="4" {
                assert_eq!(state.rows[0].id.to_string(),std::fs::read_to_string(std::env::var_os("QA_ORDER").unwrap()).unwrap());
                assert_eq!(state.rows.iter().find(|r|r.name=="loopback").unwrap().remaining,Some(2048));
                // Capture from the runner, outside AppImage's loader and PATH.
                let ready=std::path::PathBuf::from(std::env::var_os("QA_CAPTURE_READY").unwrap());
                let captured=std::path::PathBuf::from(std::env::var_os("QA_CAPTURE_OK").unwrap());
                let temp=ready.with_extension("tmp");
                std::fs::write(&temp,format!("readback-ok:{}",std::process::id())).unwrap();
                std::fs::rename(temp,ready).unwrap();
                for _ in 0..500 {
                    if captured.exists() {break}
                    cx.background_executor().timer(Duration::from_millis(50)).await;
                }
                assert_eq!(std::fs::read(captured).unwrap(),b"captured");
            }
            std::fs::write(std::env::var_os("QA_FRAME").unwrap(), b"drawn").unwrap();
            cx.update(|cx|cx.quit());
