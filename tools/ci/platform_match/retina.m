// A second screen with two pixels to the point, for the test alone. Prints its number and stays until it is ended.
#import <Cocoa/Cocoa.h>
@interface CGVirtualDisplayDescriptor : NSObject
@property(retain) dispatch_queue_t queue; @property(retain) NSString *name; @property uint32_t maxPixelsWide, maxPixelsHigh, productID, vendorID, serialNum; @property CGSize sizeInMillimeters; @property(copy) void (^terminationHandler)(id, id);
@end
@interface CGVirtualDisplayMode : NSObject
- (instancetype)initWithWidth:(uint32_t)w height:(uint32_t)h refreshRate:(double)r;
@end
@interface CGVirtualDisplaySettings : NSObject
@property(retain) NSArray *modes; @property uint32_t hiDPI;
@end
@interface CGVirtualDisplay : NSObject
@property(readonly) uint32_t displayID;
- (instancetype)initWithDescriptor:(CGVirtualDisplayDescriptor *)d; - (BOOL)applySettings:(CGVirtualDisplaySettings *)s;
@end
int main(void) { @autoreleasepool {
  CGVirtualDisplayDescriptor *d = [CGVirtualDisplayDescriptor new]; d.queue = dispatch_get_main_queue(); d.name = @"Retina"; d.maxPixelsWide = 2880; d.maxPixelsHigh = 1800;
  d.sizeInMillimeters = CGSizeMake(300, 190); d.productID = 0x1234; d.vendorID = 0x3456; d.serialNum = 1; d.terminationHandler = ^(id a, id b) {};
  CGVirtualDisplay *v = [[CGVirtualDisplay alloc] initWithDescriptor:d]; CGVirtualDisplaySettings *s = [CGVirtualDisplaySettings new]; s.hiDPI = 1;
  s.modes = @[[[CGVirtualDisplayMode alloc] initWithWidth:1440 height:900 refreshRate:60]]; BOOL ok = [v applySettings:s]; printf("%u %d\n", v.displayID, ok); fflush(stdout); [[NSRunLoop mainRunLoop] run]; [v description];
} return 0; }
