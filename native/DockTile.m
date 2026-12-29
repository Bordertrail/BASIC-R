#import "dock_icon.h"

@interface BASICRDockTile : NSObject <NSDockTilePlugIn>
@property(nonatomic,strong) NSUserDefaults *defaults;
@property(nonatomic,strong) NSNotificationCenter *center;
@property(nonatomic,strong) NSDockTile *tile;
@end

@implementation BASICRDockTile
- (instancetype)init {
    return [self initWithDefaults:[[NSUserDefaults alloc] initWithSuiteName:WB_TILE_DOMAIN]
                          center:NSDistributedNotificationCenter.defaultCenter];
}

- (instancetype)initWithDefaults:(NSUserDefaults *)defaults center:(NSNotificationCenter *)center {
    self=[super init];
    if(self){
        _defaults=defaults;
        _center=center;
    }
    return self;
}

- (void)dealloc {
    [_center removeObserver:self];
}

- (void)setDockTile:(NSDockTile *)tile {
    if(!NSThread.isMainThread){
        dispatch_async(dispatch_get_main_queue(),^{[self setDockTile:tile];});
        return;
    }
    [self.center removeObserver:self];
    self.tile=tile;
    if(!tile)return;
    [self.center addObserver:self selector:@selector(refresh:) name:WB_TILE_CHANGE object:nil];
    [self refresh:nil];
}

- (void)refresh:(NSNotification *)notification {
    if(!NSThread.isMainThread){
        dispatch_async(dispatch_get_main_queue(),^{[self refresh:nil];});
        return;
    }
    NSDockTile *tile=self.tile;
    if(!tile)return;
    [self.defaults synchronize];
    NSData *data=[self.defaults dataForKey:WB_TILE_PNG];
    // Only decode the bounded 512px PNG produced by wbTilePixels.
    const uint8_t header[]={137,80,78,71,13,10,26,10,0,0,0,13,'I','H','D','R',0,0,2,0,0,0,2,0};
    NSImage *image=nil;
    if(data.length>=sizeof(header) && data.length<2*1024*1024 &&
       !memcmp(data.bytes,header,sizeof(header)))image=[[NSImage alloc] initWithData:data];
    if(!image.valid){
        image=nil;
        if(@available(macOS 26.0,*)){}else{
            NSBundle *bundle=[NSBundle bundleForClass:self.class];
            NSURL *url=[bundle URLForResource:@"AppIconImage" withExtension:@"png"];
            if(url)image=[[NSImage alloc] initWithContentsOfURL:url];
        }
    }
    NSImageView *view=nil;
    if(image){
        view=[[NSImageView alloc] initWithFrame:(NSRect){NSZeroPoint,tile.size}];
        view.wantsLayer=YES;
        view.imageScaling=NSImageScaleProportionallyUpOrDown;
        view.image=image;
    }
    tile.contentView=view;
    [tile display];
}
@end
