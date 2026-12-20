// Fuck压缩 · iOS — app entry point.
// All compression / archive / extract logic lives in fuck-core (Rust) behind the C ABI
// wrapper in FKCore; FKRootVC is the whole UI (programmatic UIKit, no storyboards).
#import <UIKit/UIKit.h>
#import "FKRootVC.h"
#import "FKCrash.h"

/// Posted when another app / the Files app asks us to open a document ("Open in Fuck压缩").
static NSString *const FKOpenURLNotification = @"FKOpenURLNotification";

@interface FKAppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end

@implementation FKAppDelegate
- (BOOL)application:(UIApplication *)application didFinishLaunchingWithOptions:(NSDictionary *)launchOptions {
    (void)application;
    self.window = [[UIWindow alloc] initWithFrame:[UIScreen mainScreen].bounds];
    self.window.backgroundColor = UIColor.whiteColor;
    // The UI uses a fixed light palette (same as the desktop / Android clients); forcing the
    // light appearance keeps system controls (alerts, navigation bars, keyboard, pickers) from
    // flipping to dark and clashing with it.
    self.window.overrideUserInterfaceStyle = UIUserInterfaceStyleLight;
    self.window.rootViewController = [FKRootVC new];
    [self.window makeKeyAndVisible];
    NSURL *url = launchOptions[UIApplicationLaunchOptionsURLKey];
    if ([url isKindOfClass:[NSURL class]]) {
        dispatch_async(dispatch_get_main_queue(), ^{
            [[NSNotificationCenter defaultCenter] postNotificationName:FKOpenURLNotification object:url];
        });
    }
    return YES;
}

- (BOOL)application:(UIApplication *)app openURL:(NSURL *)url options:(NSDictionary<UIApplicationOpenURLOptionsKey, id> *)options {
    (void)app; (void)options;
    if (url.isFileURL) {
        [[NSNotificationCenter defaultCenter] postNotificationName:FKOpenURLNotification object:url];
        return YES;
    }
    return NO;
}
@end

int main(int argc, char *argv[]) {
    @autoreleasepool {
        FKCrashInstallHandlers();
        return UIApplicationMain(argc, argv, nil, NSStringFromClass([FKAppDelegate class]));
    }
}
