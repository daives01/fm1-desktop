#import <AppKit/AppKit.h>

extern NSView *fm1_au_view(void *unit);

@interface FM1DesktopAUFactory : NSObject
@end

@implementation FM1DesktopAUFactory
- (unsigned)interfaceVersion {
    return 0;
}
- (NSView *)uiViewForAudioUnit:(void *)unit withSize:(NSSize)size {
    return fm1_au_view(unit);
}
@end

Class fm1_au_factory(void) {
    return [FM1DesktopAUFactory class];
}
