import Foundation

/// Calls the library with a file in the folder that this app may write to.
private func check(_ count: UInt64) -> UInt64 {
    let path = Array((NSTemporaryDirectory() + "vega-check-\(ProcessInfo.processInfo.processIdentifier)").utf8)
    return vega_check(path, path.count, count)
}

/// Calls the library twice on this thread and then on one that Swift starts, and prints what it gives.
func printChecks(_ count: UInt64) {
    var results = [check(count), check(count)]
    let ended = DispatchSemaphore(value: 0)
    let thread = Thread {
        results.append(check(count))
        ended.signal()
    }
    thread.start()
    ended.wait()
    print("vega_check:", results.map(String.init).joined(separator: " "))
}
