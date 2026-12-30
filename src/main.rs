//! CalcScore 桌面入口：复用 lib.rs 中的同一套 HTTP 服务与转谱引擎。

fn main() {
    let addr = std::env::var("ADDR").unwrap_or_else(|_| "0.0.0.0:8080".into());
    match calcscore::start_server(&addr) {
        Ok(port) => println!("CalcScore 已启动：http://127.0.0.1:{port}  （移动端与电脑端均可用）"),
        Err(e) => {
            eprintln!("无法监听 {addr}：{e}");
            std::process::exit(1);
        }
    }
    loop {
        std::thread::park();
    }
}
