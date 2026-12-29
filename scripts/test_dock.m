// Load the actual signed plug-in in a private host. Never attach to the Dock,
// open a window, send a distributed notification or write a user preference.
#import "../native/dock_icon.h"
#include <assert.h>

@interface LocalTile : NSObject
@property(nonatomic) NSSize size;
@property(nonatomic,strong) NSImageView *contentView;
@property(nonatomic) NSUInteger displays;
@end
@implementation LocalTile
- (void)display {
    assert(NSThread.isMainThread);
    self.displays++;
}
@end

@interface LocalStore : NSObject
@property(nonatomic,strong) NSData *pixels;
@end
@implementation LocalStore
- (void)setObject:(NSData *)data forKey:(NSString *)key {
    assert([key isEqual:WB_TILE_PNG]);
    self.pixels=data;
}
- (id)objectForKey:(NSString *)key {
    assert([key isEqual:WB_TILE_PNG]);
    return self.pixels;
}
- (NSData *)dataForKey:(NSString *)key {return [self objectForKey:key];}
- (void)removeObjectForKey:(NSString *)key {[self setObject:nil forKey:key];}
- (BOOL)synchronize {return YES;}
@end

@protocol TileHost <NSDockTilePlugIn>
- (instancetype)initWithDefaults:(NSUserDefaults *)defaults center:(NSNotificationCenter *)center;
@end

static void validate(LocalTile *tile, NSData *data, NSUInteger displays) {
    assert(tile.displays==displays);
    if(data){
        assert(NSEqualSizes(tile.contentView.frame.size,tile.size));
        NSImage *expected=[[NSImage alloc] initWithData:data];
        assert([wbTilePixels(expected) isEqual:wbTilePixels(tile.contentView.image)]);
    }else if(@available(macOS 26.0,*)){
        assert(!tile.contentView);
    }else{
        assert(tile.contentView.image.valid);
    }
}

int main(int argc,const char **argv) {
    @autoreleasepool{
        assert(argc==2);
        NSURL *path=[NSURL fileURLWithPath:[NSString stringWithUTF8String:argv[1]]];
        NSBundle *bundle=[NSBundle bundleWithURL:path];
        assert([bundle.bundleIdentifier isEqual:WB_TILE_DOMAIN]);
        Class type=bundle.principalClass;
        assert(type && [type conformsToProtocol:@protocol(NSDockTilePlugIn)]);
        NSNotificationCenter *changes=[[NSNotificationCenter alloc] init];
        LocalStore *store=[LocalStore new];
        NSUserDefaults *defaults=(id)store;
        assert(!wbStoreTilePixels(defaults,nil));
        LocalTile *tile=[LocalTile new];
        tile.size=NSMakeSize(104,104);
        id<TileHost> host=[(id<TileHost>)[type alloc] initWithDefaults:defaults center:changes];
        [host setDockTile:(id)tile];
        validate(tile,nil,1);
        NSImage *source=[[NSImage alloc] initWithContentsOfFile:@"resources/BASIC-R.iconset/icon_128x128.png"];
        NSData *pixels=wbTilePixels(source);
        assert(pixels.length>0 && pixels.length<2*1024*1024);
        assert(wbStoreTilePixels(defaults,pixels));
        assert(!wbStoreTilePixels(defaults,pixels));
        [changes postNotificationName:WB_TILE_CHANGE object:nil];
        validate(tile,pixels,2);
        [host setDockTile:nil];
        [changes postNotificationName:WB_TILE_CHANGE object:nil];
        validate(tile,pixels,2);
        host=[(id<TileHost>)[type alloc] initWithDefaults:defaults center:changes];
        [host setDockTile:(id)tile];
        validate(tile,pixels,3);
        assert(wbStoreTilePixels(defaults,[@"bad data" dataUsingEncoding:NSUTF8StringEncoding]));
        [changes postNotificationName:WB_TILE_CHANGE object:nil];
        validate(tile,nil,4);
        assert(wbStoreTilePixels(defaults,nil));
        [changes postNotificationName:WB_TILE_CHANGE object:nil];
        validate(tile,nil,5);
        [host setDockTile:nil];
        printf("Dock plug-in default, apply, unchanged, detach, restore, invalid, clear passed (%zu bytes)\n",pixels.length);
    }
    return 0;
}
