// The registry is weak so a global appearance change cannot retain a window.
static NSHashTable<WBSourceView *> *wbEditors;


// Copy the current configuration's six graph lanes. The font is a retained
// CoreText object, independent of the lifetime of the surface after this call.
void wb_git_palette(uint32_t *out){
    for(size_t i=0;i<6;i++){
        ghostty_config_color_s c=editorPalette.colors[1+i];
        out[i]=((uint32_t)c.r<<16)|((uint32_t)c.g<<8)|c.b;
    }
}
double wb_surface_font(void *view,void *context,void (*receive)(void *,const uint8_t *,size_t)){
    WBTerminal *terminal=(__bridge WBTerminal *)view;
    if(!terminal.surface)return 0;
    NSFont *font=CFBridgingRelease(ghostty_surface_quicklook_font(terminal.surface));
    NSData *family=[font.familyName dataUsingEncoding:NSUTF8StringEncoding];
    if(!family.length)return 0;
    receive(context,family.bytes,family.length);
    return font.pointSize;
}
void wb_system_monospace(void *context,void (*receive)(void *,const uint8_t *,size_t)){
    NSFont *font=[NSFont monospacedSystemFontOfSize:11 weight:NSFontWeightRegular];
    NSData *family=[font.familyName dataUsingEncoding:NSUTF8StringEncoding];
    if(family.length)receive(context,family.bytes,family.length);
}
void wb_font_families(void *context,void (*receive)(void *,const unsigned char *,size_t)){
    NSArray *families=NSFontManager.sharedFontManager.availableFontFamilies;
    NSData *data=[[families componentsJoinedByString:@"\n"] dataUsingEncoding:NSUTF8StringEncoding];
    receive(context,data.bytes,data.length);
}
static NSFont *wb_choose_font(const char *family,uint8_t size,NSFont *fallback){
    if(!family && !size)return fallback;
    CGFloat points=size ?: fallback.pointSize;
    if(family){
        NSFont *font=[NSFontManager.sharedFontManager fontWithFamily:[NSString stringWithUTF8String:family] traits:0 weight:5 size:points];
        if(font)return font;
    }
    return [NSFont fontWithDescriptor:fallback.fontDescriptor size:points] ?: fallback;
}
static NSColor *wbEditorBackground,*wbEditorForeground;
// Cache the resolved faces' measured line heights with the style. In
// particular, a file tree without an explicit font inherits the interface.
static float wbTreeLine=16,wbInterfaceLine=16;
float wb_workspace_line_height(bool tree){
    return tree?wbTreeLine:wbInterfaceLine;
}
static NSString *wbEditorFamily;
static uint8_t wbEditorPoints;
// A layout pass after the history row appears can shrink an NSTextView to
// the clip width if only the short, newly appended lines have been measured.
// Resolve the full bounded log before restoring the reader's horizontal offset.
static void wbRestoreTaskViewport(WBSourceView *view,NSPoint origin){
    NSScrollView *scroll=view.enclosingScrollView;
    [view.layoutManager ensureLayoutForTextContainer:view.textContainer];
    NSRect used=[view.layoutManager usedRectForTextContainer:view.textContainer];
    CGFloat width=ceil(NSMaxX(used))+2*view.textContainerInset.width;
    CGFloat height=ceil(NSMaxY(used))+2*view.textContainerInset.height;
    view.minSize=NSMakeSize(width,0);
    [view setFrameSize:NSMakeSize(MAX(width,scroll.contentSize.width),MAX(height,scroll.contentSize.height))];
    // A history entry may be much shorter than the live log. Scrolling
    // beyond its new end leaves an apparently empty clip view in AppKit.
    NSRect clip=scroll.contentView.bounds;
    clip.origin=origin;
    [scroll.contentView scrollToPoint:[scroll.contentView constrainBoundsRect:clip].origin];
    [scroll reflectScrolledClipView:scroll.contentView];
}
static void wbLocationStyle(WBSourceView *view,NSColor *ink){
    view.linkTextAttributes=@{NSForegroundColorAttributeName:ink,
        NSUnderlineStyleAttributeName:@(NSUnderlineStyleSingle),NSCursorAttributeName:NSCursor.pointingHandCursor};
}
static void wbApplyEditorStyle(WBSourceView *view){
    // A font rewrite while an input method owns marked text can end the
    // composition. The project poll will retry once it has been committed.
    if(view.hasMarkedText){view.needsStyle=YES;return;}
    view.needsStyle=NO;
    NSPoint taskOrigin=view.taskOutput ? view.enclosingScrollView.contentView.bounds.origin : NSZeroPoint;
    NSFont *font=view.terminalFace
        ? wb_choose_font(wbEditorFamily.UTF8String,wbEditorPoints,view.terminalFace)
        : wbEditorFont ?: [NSFont monospacedSystemFontOfSize:13 weight:NSFontWeightRegular];
    if(![view.documentFace isEqual:font]){
        view.documentFace=font;
        view.font=font;
    }
    NSColor *ink=wbEditorForeground ?: wbRGB(0xe1e5ef);
    view.backgroundColor=wbEditorBackground ?: wbRGB(0x1e2128);
    view.textColor=ink;
    view.insertionPointColor=ink;
    view.selectedTextAttributes=@{NSBackgroundColorAttributeName:[ink colorWithAlphaComponent:0.23]};
    NSScrollView *scroll=view.enclosingScrollView;
    if(view.taskOutput || (view.diffStyle && view.taskLog))wbLocationStyle(view,ink);
    scroll.backgroundColor=view.backgroundColor;
    scroll.scrollerKnobStyle=[ink colorUsingColorSpace:NSColorSpace.sRGBColorSpace].brightnessComponent>0.5
        ?NSScrollerKnobStyleLight:NSScrollerKnobStyleDark;
    // A palette reload may leave the visible range unchanged. Remove the
    // old temporary runs before drawing the new ones, including hidden runs.
    if(view.painted.length && NSMaxRange(view.painted)<=view.string.length)
        [view.layoutManager removeTemporaryAttribute:NSForegroundColorAttributeName forCharacterRange:view.painted];
    view.painted=NSMakeRange(0,0);
    wb_visible_syntax(view);
    if([scroll.verticalRulerView isKindOfClass:WBLineRuler.class]){
        WBLineRuler *ruler=(WBLineRuler *)scroll.verticalRulerView;
        ruler.documentFace=font;
        [ruler updateThickness];
    }
    if(view.taskOutput)wbRestoreTaskViewport(view,taskOrigin);
}
// A project owns one font source. Never use the last focused window's font.
// Avoid rebuilding an NSFont or locking the renderer on idle polling ticks.
void wb_match_editor_faces(void *terminal,void *const *editors,size_t count){
    if(!count)return;
    WBTerminal *v=(__bridge WBTerminal *)terminal;
    WBSourceView *first=wb_source(editors[0]);
    if(!v.surface)return;
    BOOL changed=first.fontSurface!=v || first.faceEpoch!=v.faceEpoch || !first.terminalFace;
    NSFont *face=changed?CFBridgingRelease(ghostty_surface_quicklook_font(v.surface)):first.terminalFace;
    if(!face)return;
    for(size_t i=0;i<count;i++){
        WBSourceView *editor=wb_source(editors[i]);
        if(!editor.needsStyle && editor.fontSurface==v && editor.faceEpoch==v.faceEpoch && editor.terminalFace)continue;
        editor.fontSurface=v;
        editor.faceEpoch=v.faceEpoch;
        editor.terminalFace=face;
        wbApplyEditorStyle(editor);
    }
}
// The graph's invisible cells follow the active editor face even when
// Git has focus. AppKit and CoreText can differ in the font leading.
void wb_editor_grid(void *ptr, float maximum, float *out) {
    NSFont *base=wb_source(ptr).documentFace ?: wbEditorFont ?: [NSFont monospacedSystemFontOfSize:13 weight:NSFontWeightRegular];
    NSFont *face=[NSFont fontWithDescriptor:base.fontDescriptor size:MIN(base.pointSize,maximum)] ?: base;
    out[0]=[@"M" sizeWithAttributes:@{NSFontAttributeName:face}].width;
    out[1]=face.ascender-face.descender+face.leading;
}
void wb_inherit_editor_face(void *ptr,void *source,bool pattern){
    WBSourceView *primary=wb_source(source);
    if(pattern){
        WBQuery *q=(__bridge WBQuery *)ptr;
        if(!q.searchPattern)return;
        q.fontSource=primary;
        [q applyFont];
        return;
    }
    WBSourceView *view=wb_source(ptr);
    view.terminalFace=primary.terminalFace;
    wbApplyEditorStyle(view);
}
#ifdef WB_FIXTURES
static bool wbFixtureColor(NSColor *value,uint32_t rgb){
    NSColor *c=[value colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    return c && lround(c.redComponent*255)==(rgb>>16)
        && lround(c.greenComponent*255)==((rgb>>8)&255)
        && lround(c.blueComponent*255)==(rgb&255);
}
bool wb_fixture_editor_colors(void *ptr,uint32_t bg,uint32_t fg){
    WBSourceView *source=wb_source(ptr);
    return wbFixtureColor(source.backgroundColor,bg)
        && wbFixtureColor(source.enclosingScrollView.backgroundColor,bg)
        && wbFixtureColor(source.textColor,fg)
        && wbFixtureColor(source.insertionPointColor,fg);
}
double wb_fixture_editor_face(void *ptr,void *context,void (*receive)(void *,const uint8_t *,size_t)){
    WBSourceView *editor=wb_source(ptr);
    NSFont *font=editor.documentFace;
    if(!testing || !font)return 0;
    NSRange ascii=[editor.string rangeOfCharacterFromSet:[NSCharacterSet characterSetWithCharactersInString:@"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"]];
    NSFont *latin=ascii.location==NSNotFound ? nil : [editor.textStorage attribute:NSFontAttributeName atIndex:ascii.location effectiveRange:NULL];
    WBLineRuler *ruler=(WBLineRuler *)editor.enclosingScrollView.verticalRulerView;
    NSFont *digits=ruler.style[NSFontAttributeName];
    BOOL ok=(!latin || ([latin.familyName isEqualToString:font.familyName] && latin.pointSize==font.pointSize))
        && [digits.familyName isEqualToString:font.familyName] && digits.pointSize==MAX(8,font.pointSize-1);
    fprintf(stderr,"Editor glyphs head=%s latin=%s base=%s ruler=%s valid=%d\n",
        editor.font.fontName.UTF8String ?: "(empty)",latin.fontName.UTF8String ?: "(none)",
        font.fontName.UTF8String,digits.fontName.UTF8String ?: "(none)",ok);
    if(!ok)return 0;
    NSData *family=[font.familyName dataUsingEncoding:NSUTF8StringEncoding];
    if(!testing || !family.length || !editor.terminalFace)return 0;
    receive(context,family.bytes,family.length);
    return font.pointSize;
}
#endif
// Keep the parsed base until both parsing and finalization have succeeded.
// An appearance edit must never activate an unrelated on-disk command change.
static ghostty_config_t wbCandidate;
static NSArray<NSString *> *wbConfigErrors;
static bool wbCaptureErrors(ghostty_config_t config){
    uint32_t count=ghostty_config_diagnostics_count(config);
    if(!count)return false;
    NSMutableArray *messages=[NSMutableArray array];
    for(uint32_t i=0;i<count;i++){
        const char *text=ghostty_config_get_diagnostic(config,i).message;
        [messages addObject:(text?[NSString stringWithUTF8String:text]:nil) ?: @"Configuration error"];
    }
    wbConfigErrors=messages.copy;
    return true;
}
size_t wb_error_text(void *context, void (*receive)(void *,const unsigned char *,size_t)){
    NSData *data=[[wbConfigErrors componentsJoinedByString:@"\n"] dataUsingEncoding:NSUTF8StringEncoding];
    if(data)receive(context,data.bytes,data.length);
    return wbConfigErrors.count;
}
static uint32_t wbDiffBackground=UINT32_MAX;
static NSColor *wbSyntaxInk;
void wb_error_style(void *ptr){
    NSScrollView *scroll=(__bridge NSScrollView *)ptr;
    scroll.rulersVisible=NO;
    NSTextView *text=scroll.documentView;
    [wbEditors removeObject:(WBSourceView *)text];
    text.font=wbInterfaceFont ?: [NSFont monospacedSystemFontOfSize:12 weight:NSFontWeightRegular];
    ((WBSourceView *)text).documentFace=text.font;
    text.textContainerInset=NSMakeSize(16,16);
    text.textContainer.lineFragmentPadding=0;
    NSMutableParagraphStyle *style=[NSMutableParagraphStyle new];
    style.paragraphSpacing=8;
    text.defaultParagraphStyle=style;
    if(text.string.length)[text.textStorage addAttribute:NSParagraphStyleAttributeName value:style range:NSMakeRange(0,text.string.length)];
    scroll.backgroundColor=text.backgroundColor=NSColor.controlBackgroundColor;
    text.textColor=NSColor.labelColor;
    scroll.window.restorable=NO;
    scroll.window.level=NSPopUpMenuWindowLevel;
    scroll.window.titlebarAppearsTransparent=YES;
    scroll.window.contentMaxSize=NSMakeSize(960,CGFLOAT_MAX);
}
bool wb_stage_config(const char *path,bool defaults){
    wbConfigErrors=nil;
    ghostty_config_free(wbCandidate);
    wbCandidate=ghostty_config_new();
    if(!wbCandidate)return false;
    if(defaults)ghostty_config_load_default_files(wbCandidate);
    else ghostty_config_load_file(wbCandidate,path);
    if(wbHasCommandLine)ghostty_config_load_cli_args(wbCandidate);
#ifdef WB_FIXTURES
    wbConfiguredCat=NULL;
    if(testing && (getenv("WB_ORDINARY_TEST") || getenv("WB_PROJECT_EXIT") ||
                   getenv("WB_WINDOW_UNDO_TEST") || !strcmp(getenv("WB_SERVICE_SPLITS") ?: "", "history"))){
        NSString *fixture=[NSString stringWithContentsOfFile:[NSString stringWithUTF8String:path] encoding:NSUTF8StringEncoding error:NULL];
        // Keep the exact command allowlist in sync with ordinary_check.
        BOOL ordinaryPwd=getenv("WB_ORDINARY_TEST") &&
            ([fixture hasPrefix:@"command = /bin/sh -c 'pwd -P; echo WB-PWD-DONE; exec /bin/cat'\n"] ||
             [fixture hasPrefix:@"command = /bin/sh -c '/bin/sleep 0.8; pwd -P; echo WB-PWD-DONE; exec /bin/cat'\n"]);
        if(ordinaryPwd || [fixture hasPrefix:@"command = /bin/cat\n"] ||
           [fixture hasPrefix:@"command = /bin/sh -c 'pwd -P; exec /bin/cat'\n"])
            wbConfiguredCat=wbCandidate;
    }
#endif
    ghostty_config_load_recursive_files(wbCandidate);
    if(wbCaptureErrors(wbCandidate)){
        ghostty_config_free(wbCandidate);wbCandidate=NULL;
        return false;
    }
    return true;
}
extern bool wb_light_background(uint32_t);
static bool wbPublishStyle(ghostty_config_t cfg,bool override,uint32_t *colors){
    ghostty_config_color_s back={0},text={0};
    if(!ghostty_config_get(cfg,&back,"background",10) ||
       !ghostty_config_get(cfg,&text,"foreground",10))return false;
    uint32_t bg=colors[0]=((uint32_t)back.r<<16)|((uint32_t)back.g<<8)|back.b;
    uint32_t fg=colors[1]=((uint32_t)text.r<<16)|((uint32_t)text.g<<8)|text.b;
    ghostty_config_get(cfg,&editorPalette,"palette",7);
    wbReadCommands(cfg);
    wbSecureConfig(cfg);
    wbLight=wb_light_background(bg);
    BOOL night=!override && !(bg&0x808080);
    wbBackground=wbRGB(bg);
    wbForeground=wbRGB(night?0xe1e5ef:fg);
    wbHint=night?wbRGB(0xa1aabb):[wbForeground colorWithAlphaComponent:0.72];
    wbDiffBackground=override?bg:UINT32_MAX;
    wbSyntaxInk=nil;
    wbEditorBackground=night?wbRGB(0x1e2128):wbBackground;
    wbEditorForeground=wbForeground;
    wbSyncTheme(cfg);
    for(WBSourceView *editor in wbEditors){
        editor.fontSurface=nil; // Re-read even when the new face shares cell dimensions.
        wbApplyEditorStyle(editor);
    }
    wbRefreshInputStyles();
    return true;
}
bool wb_sync_appearance(bool override,uint32_t *colors){
    if(!atomic_load(&wbSchemeDirty) || !wbActiveConfig || !wbSetCoreScheme())return false;
    return wbPublishStyle(wbResolveScheme(wbActiveConfig),override,colors);
}
bool wb_apply_style(const char *const *families,const uint8_t *sizes,uint32_t requested,uint32_t *colors){
    bool override=requested<=0xffffff;
    ghostty_config_t candidate=wbCandidate;
    wbCandidate=NULL;
    ghostty_config_t cfg=ghostty_config_clone(candidate ?: wbBaseConfig);
    if(!cfg){ghostty_config_free(candidate);return false;}
    if((families[4]||sizes[4]) && !ghostty_config_set_terminal_font(cfg,families[4],sizes[4])){
        ghostty_config_free(candidate);ghostty_config_free(cfg);
        return false;
    }
    if(override)ghostty_config_set_window_background(cfg,(ghostty_config_color_s){requested>>16,requested>>8,requested});
    ghostty_config_finalize(cfg);
    // Resolution of theme files, their overrides and the contrast adjustment
    // are all part of finalize. Never publish pre-finalize colors to GPUI.
    ghostty_config_color_s back={0},text={0};
    if(wbCaptureErrors(cfg) || !ghostty_config_get(cfg,&back,"background",10) ||
        !ghostty_config_get(cfg,&text,"foreground",10)){
        ghostty_config_free(candidate);ghostty_config_free(cfg);return false;
    }
    if(candidate){ghostty_config_free(wbBaseConfig);wbBaseConfig=candidate;}
    if(candidate)for(NSWindow *window in NSApp.windows)
        if(window!=wbQuick && objc_getAssociatedObject(window,&wbDecoratedWindow))wbApplyShadow(window);
    wbLight=wb_light_background(((uint32_t)back.r<<16)|((uint32_t)back.g<<8)|back.b);
    wbSyncTheme(cfg);
    wbSetCoreScheme();
    cfg=wbResolveScheme(cfg);
    wbDockIcon(cfg);
    if(candidate){wbConfigureBindings(cfg);wbQuickConfigure();}
    wbInterfaceFont=(families[0]||sizes[0])?wb_choose_font(families[0],sizes[0],[NSFont systemFontOfSize:13]):nil;
    wbTreeFont=wb_choose_font(families[2],sizes[2],wbInterfaceFont ?: [NSFont systemFontOfSize:13]);
    wbTreeLine=[@"M" sizeWithAttributes:@{NSFontAttributeName:wbTreeFont}].height;
    wbInterfaceLine=wbInterfaceFont?[@"M" sizeWithAttributes:@{NSFontAttributeName:wbInterfaceFont}].height:16;
    wbPaletteFont=wbInterfaceFont ?: [NSFont systemFontOfSize:20 weight:NSFontWeightLight];
    wbEditorFamily=families[3]?[NSString stringWithUTF8String:families[3]]:nil;
    wbEditorPoints=sizes[3];
    NSFont *terminalFont=wb_choose_font(families[4],sizes[4],[NSFont monospacedSystemFontOfSize:13 weight:NSFontWeightRegular]);
    wbEditorFont=wb_choose_font(families[3],sizes[3],terminalFont);
    return wbPublishStyle(cfg,override,colors);
}
