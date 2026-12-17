import AppKit

final class AppDelegate: NSObject, NSApplicationDelegate {
    private var server: Process?
    private var log: FileHandle?

    func applicationDidFinishLaunching(_ notification: Notification) {
        let process = Process()
        process.executableURL = Bundle.main.resourceURL!.appendingPathComponent("aeroframe-server")
        process.arguments = Array(CommandLine.arguments.dropFirst())
        do {
            if !CommandLine.arguments.contains("--no-browser") {
                let directory = FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask)[0]
                    .appendingPathComponent("Logs/AeroFrame", isDirectory: true)
                try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
                let file = directory.appendingPathComponent("app.log")
                if !FileManager.default.fileExists(atPath: file.path) {
                    FileManager.default.createFile(atPath: file.path, contents: nil)
                }
                let handle = try FileHandle(forWritingTo: file)
                handle.seekToEndOfFile()
                log = handle
                process.standardOutput = handle
                process.standardError = handle
            }
            process.terminationHandler = { process in
                DispatchQueue.main.async {
                    if process.terminationStatus != 0 {
                        let alert = NSAlert()
                        alert.messageText = "AeroFrame 已停止"
                        alert.informativeText = "请查看 ~/Library/Logs/AeroFrame/app.log。"
                        alert.runModal()
                    }
                    NSApp.terminate(nil)
                }
            }
            try process.run()
            server = process
        } catch {
            let alert = NSAlert(error: error)
            alert.runModal()
            NSApp.terminate(nil)
        }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if let process = server, process.isRunning {
            process.terminationHandler = nil
            process.terminate()
            process.waitUntilExit()
        }
        return .terminateNow
    }
}

let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
let menu = NSMenu()
let item = NSMenuItem()
let submenu = NSMenu()
submenu.addItem(withTitle: "退出 AeroFrame", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
item.submenu = submenu
menu.addItem(item)
app.mainMenu = menu
app.run()
