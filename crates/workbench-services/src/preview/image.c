// Use ImageIO on an immutable, already checked file snapshot. Never reopen
// a URL, or let WebKit request the original file from the filesystem.
#include <CoreFoundation/CoreFoundation.h>
#include <ImageIO/ImageIO.h>
#include <stdint.h>

static int dimension(CFDictionaryRef info, CFStringRef key) {
    CFNumberRef value = CFDictionaryGetValue(info, key);
    int size = 0;
    if (value && CFGetTypeID(value) == CFNumberGetTypeID())
        CFNumberGetValue(value, kCFNumberIntType, &size);
    return size;
}

// 0 = cannot display, 1 = use converted PNG, 2..5 = browser-native format.
// Returning the original GIF or WebP preserves its animation.
int wb_inspect_image(const uint8_t *bytes, size_t length, int *dimensions,
                     void *out, void (*copy)(void *, const uint8_t *, size_t)) {
    CFDataRef data = CFDataCreateWithBytesNoCopy(NULL, bytes, length, kCFAllocatorNull);
    if (!data) return 0;
    CGImageSourceRef src = CGImageSourceCreateWithData(data, NULL);
    CFRelease(data);
    if (!src) return 0;
    int result = 0;
    CFDictionaryRef info = CGImageSourceCopyPropertiesAtIndex(src, 0, NULL);
    if (!info) goto finish;
    int w = dimension(info, kCGImagePropertyPixelWidth);
    int h = dimension(info, kCGImagePropertyPixelHeight);
    int orientation = dimension(info, kCGImagePropertyOrientation);
    CFRelease(info);
    if (w <= 0 || h <= 0 || (int64_t)w*h > 64000000 || CGImageSourceGetStatus(src) < 0)
        goto finish;
    dimensions[0] = orientation >= 5 ? h : w;
    dimensions[1] = orientation >= 5 ? w : h;
    CFStringRef type = CGImageSourceGetType(src);
    if (!type) goto finish;
    if (CFEqual(type, CFSTR("public.jpeg"))) result = 2;
    else if (CFEqual(type, CFSTR("public.png"))) result = 3;
    else if (CFEqual(type, CFSTR("com.compuserve.gif"))) result = 4;
    else if (CFEqual(type, CFSTR("org.webmproject.webp"))) result = 5;
    else {
        const void *keys[] = {kCGImageSourceCreateThumbnailFromImageAlways,
            kCGImageSourceCreateThumbnailWithTransform,kCGImageSourceThumbnailMaxPixelSize};
        int maxSide = 8192;
        CFNumberRef size = CFNumberCreate(NULL,kCFNumberIntType,&maxSide);
        const void *values[] = {kCFBooleanTrue,kCFBooleanTrue,size};
        CFDictionaryRef opts = CFDictionaryCreate(NULL,keys,values,3,NULL,NULL);
        CGImageRef frame = CGImageSourceCreateThumbnailAtIndex(src,0,opts);
        CFRelease(opts);
        CFRelease(size);
        if (!frame) goto finish;
        CFMutableDataRef png = CFDataCreateMutable(NULL,0);
        CGImageDestinationRef dest = CGImageDestinationCreateWithData(png,CFSTR("public.png"),1,NULL);
        if (dest) {
            CGImageDestinationAddImage(dest,frame,NULL);
            if (CGImageDestinationFinalize(dest) && CFDataGetLength(png) <= 48*1024*1024) {
                copy(out,CFDataGetBytePtr(png),CFDataGetLength(png));
                result = 1;
            }
            CFRelease(dest);
        }
        CFRelease(png);
        CGImageRelease(frame);
    }
finish:
    CFRelease(src);
    return result;
}
