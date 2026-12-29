// Opening a sheet, changing Spaces, and moving between screens may deliver
// several KVO changes within one run loop. Only read the final appearance on
// the main thread. Never re-enter Ghostty from a KVO or action callback.
static _Atomic bool wbSchemeDirty;
static char wbAppearanceContext;
static int wbAppliedScheme=-1;
static ghostty_config_t wbActiveConfig,wbResolvingConfig,wbConditionalConfig;

@interface WBSchemeObserver : NSObject
@end
@implementation WBSchemeObserver
- (void)observeValueForKeyPath:(NSString *)path ofObject:(id)object
                        change:(NSDictionary *)change context:(void *)context {
    if(context==&wbAppearanceContext)atomic_store(&wbSchemeDirty,true);
    else [super observeValueForKeyPath:path ofObject:object change:change context:context];
}
@end
static WBSchemeObserver *wbSchemeObserver;

static void wbSchemeStart(void){
    wbSchemeObserver=[WBSchemeObserver new];
    [NSApp addObserver:wbSchemeObserver forKeyPath:@"effectiveAppearance"
                 options:NSKeyValueObservingOptionInitial context:&wbAppearanceContext];
}
static void wbSchemeStop(void){
    if(wbSchemeObserver)[NSApp removeObserver:wbSchemeObserver forKeyPath:@"effectiveAppearance" context:&wbAppearanceContext];
    wbSchemeObserver=nil;
    wbAppliedScheme=-1;
    ghostty_config_free(wbActiveConfig);
    wbActiveConfig=NULL;
}
static bool wbSetCoreScheme(void){
    atomic_store(&wbSchemeDirty,false);
    if(!engine || !NSApp)return false;
    ghostty_color_scheme_e scheme=[NSApp.effectiveAppearance.name.lowercaseString containsString:@"dark"]?
        GHOSTTY_COLOR_SCHEME_DARK:GHOSTTY_COLOR_SCHEME_LIGHT;
    if((int)scheme==wbAppliedScheme)return false;
    wbAppliedScheme=(int)scheme;
    return true;
}

// The Zig callback may point at a temporary config re-created by replaying
// light/dark theme directives. Take ownership before returning to Zig.
static void wbCaptureScheme(ghostty_config_t cfg){
    if(!wbResolvingConfig || !cfg || cfg==wbResolvingConfig)return;
    ghostty_config_free(wbConditionalConfig);
    wbConditionalConfig=ghostty_config_clone(cfg);
}
static ghostty_config_t wbResolveScheme(ghostty_config_t cfg){
    wbResolvingConfig=cfg;
    ghostty_app_update_config_scheme(engine,cfg,(ghostty_color_scheme_e)wbAppliedScheme);
    wbResolvingConfig=NULL;
    ghostty_config_t applied=wbConditionalConfig ?: cfg;
    wbConditionalConfig=NULL;
    if(wbActiveConfig && wbActiveConfig!=cfg)ghostty_config_free(wbActiveConfig);
    if(applied!=cfg)ghostty_config_free(cfg);
    wbActiveConfig=applied;
    return applied;
}
