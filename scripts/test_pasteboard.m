// A unique AppKit board shared between two disposable processes.
// No general, find or system drag pasteboard is read or written.
#import <AppKit/AppKit.h>
#include "../native/pasteboard_text.inc"

// Advertise types lazily, in an order different from Ghostty's preference.
@interface WBLazyTypes : NSObject <NSPasteboardItemDataProvider>
@property(nonatomic) NSUInteger requests;
@end
@implementation WBLazyTypes
- (void)pasteboard:(NSPasteboard *)board item:(NSPasteboardItem *)item provideDataForType:(NSPasteboardType)type {
    self.requests++;
    [item setData:[NSData data] forType:type];
}
@end

static BOOL checkTypes(NSPasteboard *pb, NSArray *types, NSArray *expected) {
    WBLazyTypes *provider=[WBLazyTypes new];
    NSPasteboardItem *item=[NSPasteboardItem new];
    [pb clearContents];
    if(![item setDataProvider:provider forTypes:types] || ![pb writeObjects:@[item]])return NO;
    NSArray *available=wbAvailable(pb);
    fprintf(stderr,"Declared %s\n",[pb.types componentsJoinedByString:@","].UTF8String);
    BOOL matches=[available isEqualToArray:expected];
    fprintf(stderr,"Clipboard types=%s ordered=%d reads=%zu\n",
        [available componentsJoinedByString:@","].UTF8String,matches,(size_t)provider.requests);
    [pb clearContents];
    return matches && !provider.requests;
}

static int readItems(NSPasteboard *board, NSString *base) {
    NSURL *folder=[NSURL fileURLWithPath:[base stringByAppendingPathComponent:@"产物 1"] isDirectory:YES];
    NSURL *jar=[folder URLByAppendingPathComponent:@"a #$()'😀.jar"];
    NSString *paths=[NSString stringWithFormat:@"%@/产物\\ 1 %@/产物\\ 1/a\\ \\#\\$\\(\\)\\'😀.jar",base,base];
    NSString *uris=[NSString stringWithFormat:@"%@\r\n%@\r\n",folder.absoluteString,jar.absoluteString];
    if(![wbPasteText(board, NO) isEqual:paths])return 10;
    if(![wbPasteText(board, YES) isEqual:uris])return 11;
    NSArray *urls=[board readObjectsForClasses:@[NSURL.class] options:@{NSPasteboardURLReadingFileURLsOnlyKey:@YES}];
    if(urls.count!=2 || ![urls[0] isEqual:folder] || ![urls[1] isEqual:jar])return 12;
    if(![[NSString stringWithContentsOfURL:urls[1] encoding:NSUTF8StringEncoding error:nil] isEqual:@"临时归档"])return 13;
    [board clearContents];
    if(![board writeObjects:@[@"第一行\n第二行 🦀", @"备注"]])return 14;
    return 0;
}

// The receiving app runs separately, after this writer has exited.
static int terminalBoards(NSString *prefix, NSString *root, BOOL release) {
    if(![prefix hasPrefix:@"WB-Drop-"] ||
       ![[NSUUID alloc] initWithUUIDString:[prefix substringFromIndex:8]])return 15;
    for(NSNumber *step in @[@5,@7,@14,@20]){
        NSPasteboard *pb=[NSPasteboard pasteboardWithName:[prefix stringByAppendingFormat:@"-%@",step]];
        if(release){[pb releaseGlobally];continue;}
        [pb clearContents];
        if(step.intValue==5){
            NSMutableArray *files=[NSMutableArray array];
            for(NSString *name in @[@"drag 1?.md",@"二(2).txt"]){
                NSString *path=[root stringByAppendingPathComponent:name];
                if(![name writeToFile:path atomically:YES encoding:NSUTF8StringEncoding error:nil])return 16;
                NSURL *url=[NSURL fileURLWithFileSystemRepresentation:path.fileSystemRepresentation isDirectory:NO relativeToURL:nil];
                if(files.count){[files addObject:url];continue;}
                NSPasteboardItem *item=[NSPasteboardItem new];
                if(![item setString:url.absoluteString forType:NSPasteboardTypeFileURL] ||
                   ![item setString:@"UNUSED_FALLBACK" forType:NSPasteboardTypeString])return 17;
                [files addObject:item];
            }
            if(![pb writeObjects:files])return 18;
        }else{
            NSString *text=step.intValue==7?@" TEXT_DROP 拖入😀":step.intValue==14?@"DENIED_DROP\nNO":@"YES_DROP\n第二行";
            if(![pb writeObjects:@[text]])return 19;
        }
    }
    return 0;
}

int main(int argc, const char **argv){
    @autoreleasepool {
        if(argc==4 && ([@(argv[1]) isEqual:@"write"] || [@(argv[1]) isEqual:@"release"]))
            return terminalBoards(@(argv[2]),@(argv[3]),[@(argv[1]) isEqual:@"release"]);
        if(argc==3 && [@(argv[1]) hasPrefix:@"WB-Test-"])
            return readItems([NSPasteboard pasteboardWithName:@(argv[1])],@(argv[2]));
        if(argc!=1)return 1;
        NSString *token=[@"WB-Test-" stringByAppendingString:NSUUID.UUID.UUIDString];
        NSString *base=[NSFileManager.defaultManager.currentDirectoryPath stringByAppendingPathComponent:token];
        if([base containsString:@" "])return 2;
        NSPasteboard *pb=[NSPasteboard pasteboardWithName:token];
        @try{
            NSFileManager *fm=NSFileManager.defaultManager;
            NSString *dir=[base stringByAppendingPathComponent:@"产物 1"];
            if(![fm createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:nil])return 3;
            NSString *path=[dir stringByAppendingPathComponent:@"a #$()'😀.jar"];
            if(![@"临时归档" writeToFile:path atomically:YES encoding:NSUTF8StringEncoding error:nil])return 4;
            // Use the same file-system representation and directory hint as GPUI.
            NSURL *folder=[NSURL fileURLWithFileSystemRepresentation:dir.fileSystemRepresentation isDirectory:YES relativeToURL:nil];
            NSURL *archive=[NSURL fileURLWithFileSystemRepresentation:path.fileSystemRepresentation isDirectory:NO relativeToURL:nil];
            [pb clearContents];
            if(![pb writeObjects:@[folder,archive]])return 5;
            NSTask *reader=[NSTask new];
            reader.executableURL=[NSURL fileURLWithPath:@(argv[0])];
            reader.arguments=@[token,base];
            if(![reader launchAndReturnError:nil])return 6;
            [reader waitUntilExit];
            if(reader.terminationStatus)return reader.terminationStatus;
            if(![wbPasteText(pb,NO) isEqual:@"第一行\n第二行 🦀 备注"] || wbPasteText(pb,YES))return 7;
            if(wbEscapeShellPath(@"/a\nb") || wbEscapeShellPath(@"relative"))return 8;
            if(!checkTypes(pb,@[NSPasteboardTypePNG,NSPasteboardTypeString,NSPasteboardTypeTIFF],
                                @[@"text/plain",@"image/png",@"image/tiff"]))return 20;
            // AppKit can add a TIFF representation of a PNG automatically.
            // Declare both to make the expected set independent of conversion.
            if(!checkTypes(pb,@[NSPasteboardTypePNG,NSPasteboardTypeFileURL,NSPasteboardTypeString,NSPasteboardTypeTIFF],
                                @[@"text/plain",@"text/uri-list",@"image/png",@"image/tiff"]))return 21;
            if(!checkTypes(pb,@[NSPasteboardTypeTIFF,NSPasteboardTypePNG],
                                @[@"image/tiff",@"image/png"]))return 22;
            puts("NSPasteboard two processes: directory=true archive=true escaped=true uris=true multiline=true");
        } @finally {
            [pb releaseGlobally];
        }
        return 0;
    }
}
