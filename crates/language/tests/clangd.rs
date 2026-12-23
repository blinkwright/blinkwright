//! Talks to the real clangd. Skipped on computers without it.

use std::{env, fs, path::Path, sync::mpsc, thread, time::Duration};

use language::{
    Clangd, Event, SwitchSourceHeader,
    lsp_types::{
        CompletionParams, CompletionResponse, DidOpenTextDocumentParams, DocumentFormattingParams,
        GotoDefinitionParams, GotoDefinitionResponse, HoverParams, Position,
        TextDocumentIdentifier, TextDocumentItem, TextDocumentPositionParams,
        notification::DidOpenTextDocument,
        request::{Completion, Formatting, GotoDefinition, HoverRequest},
    },
    path_to_uri, uri_to_path,
};

const SOURCE: &str = "#include <stdint.h>\n\
    /* più caratteri: → */ typedef struct { uint32_t speed_rpm; } motor_t;\n\
    motor_t motor;\n\
    uint32_t f(void) { return motor.sp; }\n\
    int   wrong(void) { return missing; }\n";

/// On Windows, a folder can only go after clangd, which ends a moment later.
fn remove(folder: &Path) {
    let removed = (0..100).any(|_| {
        thread::sleep(Duration::from_millis(20));
        fs::remove_dir_all(folder).is_ok()
    });
    assert!(removed, "{} is still in use", folder.display());
}

#[test]
fn completes_explains_and_reports_problems() {
    let Some(program) = tools::find(tools::Tool::Clangd, None) else {
        eprintln!("skipped: clangd is not installed");
        return;
    };
    let folder = env::temp_dir().join(format!("blinkwright-clangd-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    // clangd reports real paths, and /tmp is a link on macOS.
    let folder = dunce::canonicalize(folder).unwrap();
    let path = folder.join("main.c");
    fs::write(&path, SOURCE).unwrap();
    // Formatting does nothing in a project without a style.
    fs::write(folder.join(".clang-format"), "BasedOnStyle: LLVM\n").unwrap();

    let (sender, events) = mpsc::channel();
    let clangd = Clangd {
        program,
        folder,
        compiler: None,
    };
    let client = clangd.start(move |event| drop(sender.send(event))).unwrap();
    let uri = path_to_uri(&path).unwrap();
    client.notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
        text_document: TextDocumentItem::new(uri.clone(), "c".into(), 1, SOURCE.into()),
    });

    let problems = loop {
        match events.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::Diagnostics {
                path: p,
                diagnostics,
                ..
            } if p == path => break diagnostics,
            Event::Diagnostics { .. } => {}
            Event::Closed => panic!("clangd ended"),
        }
    };
    assert!(
        problems.iter().any(|p| p.message.contains("missing")),
        "{problems:?}"
    );
    assert!(
        !problems.iter().any(|p| p.message.contains("stdint")),
        "{problems:?}"
    );

    let column = SOURCE.lines().nth(3).unwrap().find("sp;").unwrap() as u32 + 2;
    let request = client.request::<Completion>(CompletionParams {
        text_document_position: TextDocumentPositionParams::new(
            TextDocumentIdentifier::new(uri.clone()),
            Position::new(3, column),
        ),
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
        context: None,
    });
    let items = match block_on(request).unwrap().unwrap() {
        CompletionResponse::Array(items) => items,
        CompletionResponse::List(list) => list.items,
    };
    assert!(
        items.iter().any(|item| item.label.trim() == "speed_rpm"),
        "{items:?}"
    );

    // The name `motor` in the function.
    let column = SOURCE.lines().nth(3).unwrap().find("motor").unwrap() as u32 + 1;
    let motor = TextDocumentPositionParams::new(
        TextDocumentIdentifier::new(uri.clone()),
        Position::new(3, column),
    );
    let hover = client.request::<HoverRequest>(HoverParams {
        text_document_position_params: motor.clone(),
        work_done_progress_params: Default::default(),
    });
    let hover = format!("{:?}", block_on(hover).unwrap().unwrap().contents);
    assert!(hover.contains("motor_t"), "{hover}");

    let definition = client.request::<GotoDefinition>(GotoDefinitionParams {
        text_document_position_params: motor,
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
    });
    let line = match block_on(definition).unwrap().unwrap() {
        GotoDefinitionResponse::Scalar(place) => place.range.start.line,
        GotoDefinitionResponse::Array(places) => places[0].range.start.line,
        GotoDefinitionResponse::Link(links) => links[0].target_selection_range.start.line,
    };
    assert_eq!(line, 2);

    let format = client.request::<Formatting>(DocumentFormattingParams {
        text_document: TextDocumentIdentifier::new(uri),
        options: Default::default(),
        work_done_progress_params: Default::default(),
    });
    assert!(!block_on(format).unwrap().unwrap().is_empty());

    drop(client);
    assert!(matches!(events.iter().last(), Some(Event::Closed)));
    remove(&clangd.folder);
}

#[test]
fn switches_between_header_and_source() {
    let Some(program) = tools::find(tools::Tool::Clangd, None) else {
        eprintln!("skipped: clangd is not installed");
        return;
    };
    let folder = env::temp_dir().join(format!("blinkwright-switch-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let folder = dunce::canonicalize(folder).unwrap();
    let source = folder.join("motor.c");
    fs::write(&source, "").unwrap();
    fs::write(folder.join("motor.h"), "").unwrap();

    let client = Clangd {
        program,
        folder,
        compiler: None,
    }
    .start(|_| {})
    .unwrap();
    let uri = path_to_uri(&source).unwrap();
    client.notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
        text_document: TextDocumentItem::new(uri.clone(), "c".into(), 1, "".into()),
    });
    let header = client.request::<SwitchSourceHeader>(TextDocumentIdentifier::new(uri));
    let header = block_on(header).unwrap().unwrap();
    assert_eq!(uri_to_path(&header), Some(source.with_extension("h")));

    drop(client);
    remove(source.parent().unwrap());
}

/// With `compile_commands.json`, clangd asks the compiler for its headers.
#[test]
fn finds_the_headers_of_the_arm_compiler() {
    let (Some(program), Some(compilers)) = (
        tools::find(tools::Tool::Clangd, None),
        tools::compiler_folders(None).into_iter().next(),
    ) else {
        eprintln!("skipped: clangd or the Arm compiler is not installed");
        return;
    };
    let folder = env::temp_dir().join(format!("blinkwright-arm-{}", std::process::id()));
    fs::create_dir_all(folder.join("build")).unwrap();
    let folder = dunce::canonicalize(folder).unwrap();
    let path = folder.join("main.c");
    // The libraries of the compiler, which clang does not have.
    let source = "#include <stdio.h>\n#include <math.h>\n\
        #if !defined(__ARM_ARCH_7EM__) || BOARD != 7\n#error wrong options\n#endif\n\
        int main(void) { return printf(\"%f\", sqrt(2.0)); }\n";
    fs::write(&path, source).unwrap();
    let command = serde_json::json!([{
        "directory": folder,
        "file": path,
        "arguments": [
            compilers.join("arm-none-eabi-gcc"), "-mcpu=cortex-m4", "-mthumb",
            "-DBOARD=7", "-mfp16-format=ieee", "-fno-reorder-functions", "-c", path,
        ],
    }]);
    let database = folder.join("build/compile_commands.json");
    fs::write(database, command.to_string()).unwrap();

    let (sender, events) = mpsc::channel();
    let clangd = Clangd {
        program,
        folder,
        compiler: None,
    };
    let client = clangd.start(move |event| drop(sender.send(event))).unwrap();
    client.notify::<DidOpenTextDocument>(DidOpenTextDocumentParams {
        text_document: TextDocumentItem::new(
            path_to_uri(&path).unwrap(),
            "c".into(),
            1,
            source.into(),
        ),
    });
    loop {
        match events.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::Diagnostics {
                path: p,
                diagnostics,
                ..
            } if p == path => {
                // Clang does not know two of the options, which Zephyr gives.
                assert!(diagnostics.is_empty(), "{diagnostics:?}");
                break;
            }
            Event::Diagnostics { .. } => {}
            Event::Closed => panic!("clangd ended"),
        }
    }
    // It writes its index into the build folder until it ends.
    drop(client);
    assert!(matches!(events.iter().last(), Some(Event::Closed)));
    remove(&clangd.folder);
}

fn block_on<F: Future>(future: F) -> F::Output {
    struct Unpark(thread::Thread);
    impl std::task::Wake for Unpark {
        fn wake(self: std::sync::Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = std::sync::Arc::new(Unpark(thread::current())).into();
    let mut future = std::pin::pin!(future);
    loop {
        match future
            .as_mut()
            .poll(&mut std::task::Context::from_waker(&waker))
        {
            std::task::Poll::Ready(value) => return value,
            std::task::Poll::Pending => thread::park(),
        }
    }
}
