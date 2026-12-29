// A project menu item is an AppKit view. Render the real selected row once,
// then erode its premultiplied pixels while the original hit region stays put.
typedef struct {
    float x,y,birth,life,phase,speed,size;
    bool text;
} WBProjectSpark;

static float wbDustSmooth(float t) {
    t=fminf(1,fmaxf(0,t));
    return t*t*(3-2*t);
}
static float wbDustRandom(uint32_t *state) {
    *state=*state*1664525u+1013904223u;
    return (*state>>8)*(1.f/16777216.f);
}
static float wbDustNoise(const float *grid,float x,float y) {
    int i=(int)floorf(x),j=(int)floorf(y);
    float u=wbDustSmooth(x-i),v=wbDustSmooth(y-j);
    unsigned a=(unsigned)(j*128+i);
    float top=grid[a&4095]*(1-u)+grid[(a+1)&4095]*u;
    float bottom=grid[(a+128)&4095]*(1-u)+grid[(a+129)&4095]*u;
    return top*(1-v)+bottom*v;
}

@interface WBProjectDust : NSObject
- (instancetype)initWithSize:(NSSize)size paint:(void (^)(void))paint;
- (void)drawProgress:(CGFloat)progress;
@end

@implementation WBProjectDust {
    CGContextRef _source,_frame;
    NSMutableData *_times,*_particles;
    NSSize _size;
    size_t _width,_height,_count;
}

- (instancetype)initWithSize:(NSSize)size paint:(void (^)(void))paint {
    self=[super init];
    if(!self || size.width<24 || size.height<1 || size.width>4096 || size.height>128)return nil;
    _size=size;
    // Match the grain of the 3x preview independently of display scale.
    _width=ceil(size.width*3);
    _height=ceil(size.height*3);
    CGColorSpaceRef rgb=CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGBitmapInfo format=kCGBitmapByteOrder32Big|kCGImageAlphaPremultipliedLast;
    _source=CGBitmapContextCreate(NULL,_width,_height,8,_width*4,rgb,format);
    _frame=CGBitmapContextCreate(NULL,_width,_height,8,_width*4,rgb,format);
    CGColorSpaceRelease(rgb);
    if(!_source || !_frame)return nil;
    CGContextScaleCTM(_source,_width/size.width,_height/size.height);
    [NSGraphicsContext saveGraphicsState];
    NSGraphicsContext.currentContext=[NSGraphicsContext graphicsContextWithCGContext:_source flipped:NO];
    paint();
    [NSGraphicsContext restoreGraphicsState];

    // One stable noise field per press. A pixel's start time follows an
    // irregular front moving leftwards. Each spark detaches from that front.
    uint32_t seed=48531;
    float grid[4096];
    for(size_t i=0;i<4096;i++)grid[i]=wbDustRandom(&seed);
    _times=[NSMutableData dataWithLength:_width*_height*sizeof(float)];
    float *times=_times.mutableBytes;
    for(size_t j=0;j<_height;j++)for(size_t i=0;i<_width;i++){
        float x=i/3.f,y=j/3.f,a=x/9+8,b=y/8+16;
        float noise=.49f*wbDustNoise(grid,a,b)+.26f*wbDustNoise(grid,2.05f*a+7,2.05f*b-8)
            +.15f*wbDustNoise(grid,4*a+17,4*b+21)+.07f*wbDustNoise(grid,8*a-9,8*b)+.03f*wbDustNoise(grid,16*a,16*b);
        float start=.03f+.76f*(1-(x-5)/(size.width-10))+.26f*(noise-.5f)
            +.14f*(wbDustRandom(&seed)-.5f)+.005f*(y-size.height/2);
        times[j*_width+i]=fminf(.877f,fmaxf(.001f,start));
    }
    const uint8_t *src=CGBitmapContextGetData(_source);
    _count=MIN(5000,ceil((size.width-10)*1550/156));
    _particles=[NSMutableData dataWithLength:_count*sizeof(WBProjectSpark)];
    WBProjectSpark *sparks=_particles.mutableBytes;
    for(size_t i=0;i<_count;i++){
        WBProjectSpark *s=&sparks[i];
        s->x=5+wbDustRandom(&seed)*(size.width-10);
        s->y=wbDustRandom(&seed)*size.height;
        size_t pixel=MIN(_height-1,(size_t)(s->y*3))*_width+MIN(_width-1,(size_t)(s->x*3));
        s->birth=times[pixel]+.108f*(.3f+.6f*wbDustRandom(&seed));
        s->life=.065f+.17f*wbDustRandom(&seed);
        s->phase=6.283185f*wbDustRandom(&seed);
        s->speed=6+36*wbDustRandom(&seed);
        s->size=wbDustRandom(&seed);
        s->text=src[4*pixel]>130;
    }
    CGContextScaleCTM(_frame,_width/size.width,_height/size.height);
    CGContextSetBlendMode(_frame,kCGBlendModePlusLighter);
    return self;
}

- (void)drawProgress:(CGFloat)progress {
    if(progress>=1)return;
    const uint8_t *src=CGBitmapContextGetData(_source);
    uint8_t *dst=CGBitmapContextGetData(_frame);
    const float *times=_times.bytes;
    float onset=wbDustSmooth(progress*9),tail=wbDustSmooth((1-progress)/.13);
    for(size_t i=0;i<_width*_height;i++,src+=4,dst+=4){
        float q=(progress-times[i])/.108f;
        if(q>=1 || !src[3]){memset(dst,0,4);continue;}
        if(q<=-1.02f){memcpy(dst,src,4);continue;}
        float alpha=1-wbDustSmooth(q);
        float wave=wbDustSmooth(q+1.02f)*onset,glow=wbDustSmooth(q+.33f);
        float keep=(1-wave)*alpha,cyan=alpha*wave*src[3]/255;
        dst[0]=src[0]*keep+cyan*(29+112*glow);
        dst[1]=src[1]*keep+cyan*(171+79*glow);
        dst[2]=src[2]*keep+cyan*(242+13*glow);
        dst[3]=src[3]*alpha;
    }
    const WBProjectSpark *sparks=_particles.bytes;
    for(size_t i=0;i<_count;i++){
        const WBProjectSpark *s=&sparks[i];
        float u=(progress-s->birth)/s->life;
        if(u<0 || u>=1)continue;
        float x=s->x+u*s->speed;
        float y=s->y+sinf(s->phase+4*u)*u*9-4*u;
        float r=(.46f+1.13f*s->size)*(1-.5f*u);
        float opacity=(1-u)*tail*wbDustSmooth(u*12)*.98f*wbDustSmooth((_size.width-x)/6);
        if(s->text)CGContextSetRGBFillColor(_frame,1,1,1,opacity);
        else if(s->size>.72f)CGContextSetRGBFillColor(_frame,.55,.98,1,opacity);
        else CGContextSetRGBFillColor(_frame,.11,.67,.95,opacity);
        CGContextFillRect(_frame,CGRectMake(x,_size.height-y-r,r,r));
    }
    CGImageRef image=CGBitmapContextCreateImage(_frame);
    if(image){
        CGContextDrawImage(NSGraphicsContext.currentContext.CGContext,(CGRect){CGPointZero,_size},image);
        CGImageRelease(image);
    }
}
- (void)dealloc {
    if(_source)CGContextRelease(_source);
    if(_frame)CGContextRelease(_frame);
}
@end
