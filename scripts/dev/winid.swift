import CoreGraphics
import Foundation
// Print the CGWindowID of the first on-screen, normal-layer window owned by the given pid.
let pid = Int32(CommandLine.arguments[1])!
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as! [[String: Any]]
for w in list {
    if let owner = w[kCGWindowOwnerPID as String] as? Int32, owner == pid,
       let layer = w[kCGWindowLayer as String] as? Int, layer == 0,
       let id = w[kCGWindowNumber as String] as? Int {
        print(id)
        break
    }
}
