bool wb_english(void);
#include "trash.inc"
bool wb_trash(const char *path,uint64_t device,uint64_t inode){
    return wbTrashReviewed(path,device,inode,nil,nil);
}
static NSPasteboard *filePasteboard(void){
    if(!testing)return NSPasteboard.generalPasteboard;
    static NSPasteboard *privateBoard;
    if(!privateBoard)privateBoard=[NSPasteboard pasteboardWithUniqueName];
    return privateBoard;
}
// NSWorkspace can return installations outside /Applications. Preserve
// BASIC's preference for Ultimate when both editions are registered.
typedef NSURL *(^WBLocateApplication)(NSString *bundle);
static NSURL *wbIDEALocation(WBLocateApplication locate){
    return locate(@"com.jetbrains.intellij") ?: locate(@"com.jetbrains.intellij.ce");
}
static NSAlert *wbMissingIDEA(BOOL english){
    NSAlert *alert=[NSAlert new];
    alert.messageText=english?@"IntelliJ IDEA was not found":@"未找到 IntelliJ IDEA";
    alert.informativeText=english?@"You can still use the project terminals.":@"仍然可以使用项目终端。";
    return alert;
}
static bool wbOpenIDEA(NSURL *directory){
    NSWorkspace *workspace=NSWorkspace.sharedWorkspace;
    NSURL *app=wbIDEALocation(^NSURL *(NSString *bundle){
        return [workspace URLForApplicationWithBundleIdentifier:bundle];
    });
    NSWorkspaceOpenConfiguration *options=NSWorkspaceOpenConfiguration.configuration;
    options.activates=NO;
#ifdef WB_FIXTURES
    if(testing){
        // Resolve the real registration above, but never start a third party
        // process or deliver a URL to one from an isolated project test.
        NSURL *ultimate=[NSURL fileURLWithPath:@"/Ultimate.app"];
        NSURL *community=[NSURL fileURLWithPath:@"/Community.app"];
        __block unsigned queries=0;
        NSURL *both=wbIDEALocation(^NSURL *(NSString *bundle){
            ++queries;
            return [bundle isEqual:@"com.jetbrains.intellij"]?ultimate:community;
        });
        NSURL *onlyCE=wbIDEALocation(^NSURL *(NSString *bundle){
            return [bundle isEqual:@"com.jetbrains.intellij.ce"]?community:nil;
        });
        NSURL *neither=wbIDEALocation(^NSURL *(NSString *bundle){return nil;});
        NSAlert *zh=wbMissingIDEA(NO),*en=wbMissingIDEA(YES);
        BOOL folder=NO;
        BOOL valid=[NSFileManager.defaultManager fileExistsAtPath:directory.path isDirectory:&folder] && folder &&
            both==ultimate && queries==1 && onlyCE==community && !neither && !options.activates &&
            [zh.messageText isEqual:@"未找到 IntelliJ IDEA"] &&
            [zh.informativeText isEqual:@"仍然可以使用项目终端。"] &&
            [en.messageText isEqual:@"IntelliJ IDEA was not found"] &&
            [en.informativeText isEqual:@"You can still use the project terminals."];
        fprintf(stderr,"Launcher IDEA precedence=%d fallback=%d missing_alert=%d background=%d opened=0 registered=%d\n",
            valid,valid,valid,valid,app!=nil);
        return valid;
    }
#endif
    if(!app){
        dispatch_async(dispatch_get_main_queue(),^{[wbMissingIDEA(wb_english()) runModal];});
        return true;
    }
    [workspace openURLs:@[directory] withApplicationAtURL:app configuration:options
        completionHandler:^(NSRunningApplication *running,NSError *error){
            if(error)dispatch_async(dispatch_get_main_queue(),^{[[NSAlert alertWithError:error] runModal];});
        }];
    return true;
}
bool wb_file_action(const char *path,int action){
    NSString *name=[NSString stringWithUTF8String:path];
    if(!name.length)return false;
    NSURL *url=[NSURL fileURLWithPath:name];
    switch(action){
        case 1:[NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[url]];return true;
        case 2:{
            NSURL *app=[NSWorkspace.sharedWorkspace URLForApplicationWithBundleIdentifier:@"com.google.Chrome"];
            if(!app)return false;
            [NSWorkspace.sharedWorkspace openURLs:@[url] withApplicationAtURL:app configuration:NSWorkspaceOpenConfiguration.configuration completionHandler:^(NSRunningApplication *app,NSError *error){if(error)dispatch_async(dispatch_get_main_queue(),^{[NSApp presentError:error];});}];
            return true;
        }
        case 6:return wbOpenIDEA(url);
        case 5:{
            // Follow the user's default editor for this extension, falling
            // back to the configured plain-text editor just as the macOS host does.
            UTType *type=url.pathExtension.length?[UTType typeWithFilenameExtension:url.pathExtension]:nil;
            NSURL *app=type?[NSWorkspace.sharedWorkspace URLForApplicationToOpenContentType:type]:nil;
            if(!app)app=[NSWorkspace.sharedWorkspace URLForApplicationToOpenContentType:UTTypePlainText];
#ifdef WB_FIXTURES
            if(testing){
                BOOL resolved=app.isFileURL && [app.pathExtension isEqual:@"app"] && url.isFileURL &&
                    [NSFileManager.defaultManager fileExistsAtPath:url.path];
                fprintf(stderr,"Configuration editor resolved=%d launched=0\n",resolved);
                return resolved;
            }
#endif
            if(!app)return false;
            [NSWorkspace.sharedWorkspace openURLs:@[url] withApplicationAtURL:app configuration:NSWorkspaceOpenConfiguration.configuration completionHandler:^(NSRunningApplication *app,NSError *error){if(error)dispatch_async(dispatch_get_main_queue(),^{[NSApp presentError:error];});}];
            return true;
        }
        case 4:{
            NSPasteboard *board=filePasteboard();
            [board clearContents];
            return [board writeObjects:@[url]];
        }
    }
    return false;
}
NSInteger wb_clip_files(void *output,void (*receive)(void *,const uint8_t *,size_t)){
    NSPasteboard *board=filePasteboard();
    if(receive){
        for(NSURL *url in [board readObjectsForClasses:@[NSURL.class] options:@{NSPasteboardURLReadingFileURLsOnlyKey:@YES}]){
            if(!url.isFileURL)continue;
            NSData *data=[url.path dataUsingEncoding:NSUTF8StringEncoding];
            if(data.length)receive(output,data.bytes,data.length);
        }
    }
    return board.changeCount;
}
bool wb_file_list(const char **paths,size_t count,bool reveal){
    NSMutableArray *urls=[NSMutableArray array];
    for(size_t i=0;i<count;i++){
        NSString *path=[NSString stringWithUTF8String:paths[i]];
        if(!path.length)return false;
        [urls addObject:[NSURL fileURLWithPath:path]];
    }
    if(!urls.count)return false;
    if(reveal){[NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:urls];return true;}
    NSPasteboard *board=filePasteboard();
    [board clearContents];
    return [board writeObjects:urls];
}

typedef bool (*WBServiceReceiver)(bool,const char **,size_t);
@interface WBServiceProvider : NSObject
@property(nonatomic) WBServiceReceiver receiver;
@end
@implementation WBServiceProvider
- (void)openTab:(NSPasteboard *)board userData:(NSString *)userData error:(NSString **)error {
    [self enqueue:board tab:YES error:error];
}
- (void)openWindow:(NSPasteboard *)board userData:(NSString *)userData error:(NSString **)error {
    [self enqueue:board tab:NO error:error];
}
- (void)enqueue:(NSPasteboard *)board tab:(BOOL)tab error:(NSString **)error {
    NSArray<NSURL *> *urls=[board readObjectsForClasses:@[NSURL.class] options:@{NSPasteboardURLReadingFileURLsOnlyKey:@YES}];
    NSMutableArray<NSString *> *paths=[NSMutableArray array];
    for(NSURL *url in urls)if(url.isFileURL && (!url.host.length || [url.host isEqual:@"localhost"]) && url.path.length)
        [paths addObject:url.path];
    if(!paths.count) {
        NSString *text=[board stringForType:NSPasteboardTypeString];
        if(text.isAbsolutePath)[paths addObject:text];
    }
    if(paths.count && paths.count<=4096){
        const char **items=calloc(paths.count,sizeof(*items));
        if(items){
            for(NSUInteger i=0;i<paths.count;i++)items[i]=paths[i].UTF8String;
            bool sent=self.receiver(tab,items,paths.count);
            free(items);
            if(sent)return;
        }
    }
    if(error)*error=@"Could not load any text from the clipboard.";
}
@end
static WBServiceProvider *wbServices;
void wb_install_services(WBServiceReceiver callback){
    wbServices=[WBServiceProvider new];
    wbServices.receiver=callback;
    if(!testing)NSApp.servicesProvider=wbServices;
}
static void wbStopServices(void){
    if(wbServices && NSApp.servicesProvider==wbServices)NSApp.servicesProvider=nil;
    wbServices=nil;
}
#ifdef WB_FIXTURES
bool wb_service_fixture(const char *dir,bool tab){
    if(!testing || !wbServices)return false;
    NSPasteboard *board=[NSPasteboard pasteboardWithUniqueName];
    NSURL *url=[NSURL fileURLWithPath:[NSString stringWithUTF8String:dir] isDirectory:YES];
    NSString *error=nil;
    [wbServices openTab:board userData:nil error:&error];
    BOOL empty=[error isEqual:@"Could not load any text from the clipboard."];
    error=nil;
    [board writeObjects:@[url,[url URLByAppendingPathComponent:@"selected.command"]]];
    if(tab)[wbServices openTab:board userData:nil error:&error];
    else [wbServices openWindow:board userData:nil error:&error];
    [board releaseGlobally];
    return empty && error==nil;
}
#endif

bool wb_default_terminal(void){
    if(testing)return false;
    NSURL *current=[NSWorkspace.sharedWorkspace URLForApplicationToOpenContentType:UTTypeUnixExecutable];
    return [current.URLByResolvingSymlinksInPath isEqual:NSBundle.mainBundle.bundleURL.URLByResolvingSymlinksInPath];
}
void wb_make_default_terminal(void){
    if(testing||wb_default_terminal())return;
    [NSWorkspace.sharedWorkspace setDefaultApplicationAtURL:NSBundle.mainBundle.bundleURL
        toOpenContentType:UTTypeUnixExecutable completionHandler:^(NSError *error){
            if(!error)return;
            dispatch_async(dispatch_get_main_queue(),^{
                NSAlert *alert=[NSAlert new];
                alert.alertStyle=NSAlertStyleWarning;
                alert.messageText=wb_english()?@"Failed to Set Default Terminal":@"无法设为默认终端";
                alert.informativeText=error.localizedDescription;
                [alert runModal];
            });
        }];
}
