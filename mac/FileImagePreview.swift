import AppKit
import ImageIO
import UniformTypeIdentifiers

enum FileImagePreview {
    private static let supportedExtensions: Set<String> = {
        let identifiers = CGImageSourceCopyTypeIdentifiers() as? [String] ?? []
        return Set(identifiers.compactMap { UTType($0) }.flatMap { $0.tags[.filenameExtension] ?? [] })
            .union(["svg", "apng"])
    }()

    static func supports(_ path: String) -> Bool {
        supportedExtensions.contains((path as NSString).pathExtension.lowercased())
    }

    static func isSVG(_ path: String) -> Bool {
        (path as NSString).pathExtension.caseInsensitiveCompare("svg") == .orderedSame
    }

    static func decode(_ data: Data, path: String) throws -> CGImage {
        // Downsample at decode time and apply EXIF orientation before displaying the first frame.
        let maxDimension = 3072
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: maxDimension,
            kCGImageSourceShouldCacheImmediately: true
        ]
        if let source = CGImageSourceCreateWithData(data as CFData, nil),
           CGImageSourceGetCount(source) > 0,
           let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) {
            return image
        }

        // AppKit provides an SVG representation on macOS versions where ImageIO has no SVG decoder.
        if isSVG(path), let image = NSImage(data: data), let rep = image.representations.first {
            let size = rep.size
            if size.width.isFinite, size.height.isFinite, min(size.width, size.height) > 0 {
                let longest = max(size.width, size.height)
                let target = min(CGFloat(maxDimension), max(1024, longest))
                let width = max(1, Int((size.width / longest * target).rounded()))
                let height = max(1, Int((size.height / longest * target).rounded()))
                if let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                           space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) {
                    NSGraphicsContext.saveGraphicsState()
                    defer { NSGraphicsContext.restoreGraphicsState() }
                    NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
                    if rep.draw(in: CGRect(x: 0, y: 0, width: width, height: height)), let raster = context.makeImage() {
                        return raster
                    }
                }
            }
        }
        throw NSError(domain: "Workbench.Files", code: 3,
                      userInfo: [NSLocalizedDescriptionKey: "无法解码图片，请检查文件格式或内容。"])
    }
}
