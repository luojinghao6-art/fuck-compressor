#import "FKRootVC.h"
#import "FKCore.h"
#import "FKCrash.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

// ======================= palette (same as Windows / Linux / Android GUI) =======================

static UIColor *hexc(uint32_t v) {
    return [UIColor colorWithRed:((v >> 16) & 255) / 255.0 green:((v >> 8) & 255) / 255.0 blue:(v & 255) / 255.0 alpha:1.0];
}
#define C_BG         hexc(0xEEF2F6)
#define C_PANEL      hexc(0xFFFFFF)
#define C_SOFT       hexc(0xF4F7FA)
#define C_LINE       hexc(0xD8E0E7)
#define C_FG         hexc(0x1F2D3D)
#define C_MUTED      hexc(0x5C6B7A)
#define C_DIM        hexc(0x8A99A8)
#define C_BLUE       hexc(0x1F5FBF)
#define C_GREEN      hexc(0x1FA04A)
#define C_RED        hexc(0xC0392B)
#define C_AMBER      hexc(0xC78A12)
#define C_BADGE_GRAY hexc(0x7B8A99)
#define C_HDR_SUB    hexc(0xCBDCF7)

// ======================= small UI helpers =======================

static UILabel *mkLabel(NSString *text, CGFloat size, UIColor *color, BOOL bold) {
    UILabel *l = [UILabel new];
    l.text = text;
    l.textColor = color;
    UIFont *base = bold ? [UIFont boldSystemFontOfSize:size] : [UIFont systemFontOfSize:size];
    l.font = [[UIFontMetrics metricsForTextStyle:UIFontTextStyleBody] scaledFontForFont:base];
    l.adjustsFontForContentSizeCategory = YES;
    l.numberOfLines = 0;
    l.translatesAutoresizingMaskIntoConstraints = NO;
    return l;
}

static UIButton *mkSmallBtn(NSString *title) {
    UIButton *b = [UIButton buttonWithType:UIButtonTypeCustom];
    [b setTitle:title forState:UIControlStateNormal];
    [b setTitleColor:C_BLUE forState:UIControlStateNormal];
    [b setTitleColor:C_DIM forState:UIControlStateDisabled];
    b.titleLabel.font = [UIFont systemFontOfSize:13 weight:UIFontWeightMedium];
    b.titleLabel.adjustsFontSizeToFitWidth = YES;
    b.titleLabel.minimumScaleFactor = 0.8;
    b.backgroundColor = C_SOFT;
    b.layer.cornerRadius = 8;
    b.layer.borderWidth = 1;
    b.layer.borderColor = C_LINE.CGColor;
    b.contentEdgeInsets = UIEdgeInsetsMake(8, 12, 8, 12);
    b.translatesAutoresizingMaskIntoConstraints = NO;
    return b;
}

static UIButton *mkBigBtn(NSString *title) {
    UIButton *b = [UIButton buttonWithType:UIButtonTypeCustom];
    [b setTitle:title forState:UIControlStateNormal];
    [b setTitleColor:UIColor.whiteColor forState:UIControlStateNormal];
    b.titleLabel.font = [UIFont boldSystemFontOfSize:15];
    b.backgroundColor = C_BLUE;
    b.layer.cornerRadius = 10;
    b.translatesAutoresizingMaskIntoConstraints = NO;
    [b.heightAnchor constraintGreaterThanOrEqualToConstant:46].active = YES;
    return b;
}

static UIButton *mkChip(NSString *title) {
    UIButton *b = [UIButton buttonWithType:UIButtonTypeCustom];
    [b setTitle:title forState:UIControlStateNormal];
    b.titleLabel.adjustsFontSizeToFitWidth = YES;
    b.titleLabel.minimumScaleFactor = 0.75;
    b.contentEdgeInsets = UIEdgeInsetsMake(7, 10, 7, 10);
    b.layer.cornerRadius = 16;
    b.layer.borderWidth = 1;
    b.translatesAutoresizingMaskIntoConstraints = NO;
    return b;
}

static void styleChips(NSArray<UIButton *> *chips, NSInteger sel) {
    for (NSInteger i = 0; i < (NSInteger)chips.count; i++) {
        UIButton *b = chips[(NSUInteger)i];
        if (i == sel) {
            [b setTitleColor:UIColor.whiteColor forState:UIControlStateNormal];
            b.backgroundColor = C_BLUE;
            b.titleLabel.font = [UIFont boldSystemFontOfSize:13];
            b.layer.borderWidth = 0;
        } else {
            [b setTitleColor:C_FG forState:UIControlStateNormal];
            b.backgroundColor = C_SOFT;
            b.titleLabel.font = [UIFont systemFontOfSize:13];
            b.layer.borderWidth = 1;
            b.layer.borderColor = C_LINE.CGColor;
        }
    }
}

static void styleChipsEnabled(NSArray<UIButton *> *chips, BOOL enabled) {
    for (UIButton *b in chips) {
        b.enabled = enabled;
        b.alpha = enabled ? 1.0 : 0.45;
    }
}

static UIStackView *mkCard(void) {
    UIStackView *s = [[UIStackView alloc] init];
    s.axis = UILayoutConstraintAxisVertical;
    s.spacing = 8;
    s.alignment = UIStackViewAlignmentFill;
    s.backgroundColor = C_PANEL;
    s.layer.cornerRadius = 10;
    s.layer.borderWidth = 1;
    s.layer.borderColor = C_LINE.CGColor;
    s.layoutMargins = UIEdgeInsetsMake(12, 14, 12, 14);
    s.layoutMarginsRelativeArrangement = YES;
    s.translatesAutoresizingMaskIntoConstraints = NO;
    return s;
}

static UIStackView *mkRow(CGFloat spacing) {
    UIStackView *r = [[UIStackView alloc] init];
    r.axis = UILayoutConstraintAxisHorizontal;
    r.alignment = UIStackViewAlignmentCenter;
    r.spacing = spacing;
    r.translatesAutoresizingMaskIntoConstraints = NO;
    return r;
}

/// Absorbs remaining horizontal space so buttons keep their natural width.
static void addRowSpacer(UIStackView *row) {
    UIView *sp = [UIView new];
    sp.translatesAutoresizingMaskIntoConstraints = NO;
    [sp setContentHuggingPriority:1 forAxis:UILayoutConstraintAxisHorizontal];
    [sp setContentCompressionResistancePriority:1 forAxis:UILayoutConstraintAxisHorizontal];
    [row addArrangedSubview:sp];
    [sp.heightAnchor constraintEqualToConstant:1].active = YES;
}

static void padField(UITextField *f, CGFloat left) {
    UIView *v = [[UIView alloc] initWithFrame:CGRectMake(0, 0, left, 34)];
    f.leftView = v;
    f.leftViewMode = UITextFieldViewModeAlways;
}

static void styleField(UITextField *f) {
    f.borderStyle = UITextBorderStyleNone;
    f.backgroundColor = C_SOFT;
    f.layer.cornerRadius = 8;
    f.layer.borderWidth = 1;
    f.layer.borderColor = C_LINE.CGColor;
    f.font = [UIFont systemFontOfSize:14];
    f.textColor = C_FG;
    f.autocorrectionType = UITextAutocorrectionTypeNo;
    f.autocapitalizationType = UITextAutocapitalizationTypeNone;
    f.translatesAutoresizingMaskIntoConstraints = NO;
    padField(f, 10);
}

static NSString *entryExt(NSString *name) {
    NSString *lower = name.lowercaseString;
    NSRange dot = [lower rangeOfString:@"." options:NSBackwardsSearch];
    if (dot.location == NSNotFound || dot.location == 0) return @"";
    return [lower substringFromIndex:dot.location + 1];
}

/// Non-existing path inside dir: "a.txt" -> "a (1).txt" when taken.
static NSString *uniquePath(NSString *dir, NSString *name) {
    NSFileManager *fm = [NSFileManager defaultManager];
    NSString *p = [dir stringByAppendingPathComponent:name];
    if (![fm fileExistsAtPath:p]) return p;
    NSString *lower = name.lowercaseString;
    NSRange dot = [lower rangeOfString:@"." options:NSBackwardsSearch];
    NSString *base = (dot.location != NSNotFound && dot.location > 0) ? [name substringToIndex:dot.location] : name;
    NSString *ext = (dot.location != NSNotFound && dot.location > 0) ? [name substringFromIndex:dot.location] : @"";
    for (NSInteger i = 1; i < 100000; i++) {
        p = [dir stringByAppendingPathComponent:[NSString stringWithFormat:@"%@ (%ld)%@", base, (long)i, ext]];
        if (![fm fileExistsAtPath:p]) return p;
    }
    return [dir stringByAppendingPathComponent:[NSString stringWithFormat:@"%@_%u%@", base, arc4random(), ext]];
}

/// Recursively copy a security-scoped folder URL into dstDir (raises NSException on failure).
static void copyTree(NSURL *src, NSString *dstDir, NSFileManager *fm) {
    NSError *e = nil;
    if (![fm createDirectoryAtPath:dstDir withIntermediateDirectories:YES attributes:nil error:&e]) {
        [NSException raise:@"FKCopy" format:@"无法创建文件夹：%@", e.localizedDescription ?: @""];
    }
    NSArray<NSURL *> *children = [fm contentsOfDirectoryAtURL:src includingPropertiesForKeys:@[NSURLIsDirectoryKey] options:0 error:&e];
    if (!children) {
        [NSException raise:@"FKCopy" format:@"无法读取文件夹内容（权限不足或文件夹已删除）"];
    }
    for (NSURL *c in children) {
        NSString *nm = FKSanitize(c.lastPathComponent.length ? c.lastPathComponent : @"file");
        NSNumber *isDir = nil;
        [c getResourceValue:&isDir forKey:NSURLIsDirectoryKey error:NULL];
        if (isDir.boolValue) {
            copyTree(c, uniquePath(dstDir, nm), fm);
        } else {
            NSString *target = uniquePath(dstDir, nm);
            if (![fm copyItemAtURL:c toURL:[NSURL fileURLWithPath:target] error:&e]) {
                [NSException raise:@"FKCopy" format:@"无法读取：%@", c.lastPathComponent ?: nm];
            }
        }
    }
}

// ======================= entry cell =======================

@interface FKEntryCell : UITableViewCell
@property (nonatomic, strong) UILabel *badge;
@property (nonatomic, strong) UILabel *name;
@property (nonatomic, strong) UILabel *sub;
@property (nonatomic, strong) UILabel *sizeLbl;
@end

@implementation FKEntryCell
- (instancetype)initWithStyle:(UITableViewCellStyle)style reuseIdentifier:(NSString *)reuseIdentifier {
    self = [super initWithStyle:style reuseIdentifier:reuseIdentifier];
    if (self) {
        self.selectionStyle = UITableViewCellSelectionStyleDefault;
        self.backgroundColor = UIColor.clearColor;
        self.contentView.backgroundColor = UIColor.clearColor;
        _badge = [UILabel new];
        _badge.textAlignment = NSTextAlignmentCenter;
        _badge.textColor = UIColor.whiteColor;
        _badge.font = [UIFont boldSystemFontOfSize:12];
        _badge.layer.cornerRadius = 6;
        _badge.layer.masksToBounds = YES;
        _badge.translatesAutoresizingMaskIntoConstraints = NO;
        _name = [UILabel new];
        _name.font = [[UIFontMetrics metricsForTextStyle:UIFontTextStyleBody] scaledFontForFont:[UIFont systemFontOfSize:14]];
        _name.adjustsFontForContentSizeCategory = YES;
        _name.textColor = C_FG;
        _name.lineBreakMode = NSLineBreakByTruncatingMiddle;
        _name.translatesAutoresizingMaskIntoConstraints = NO;
        _sub = [UILabel new];
        _sub.font = [[UIFontMetrics metricsForTextStyle:UIFontTextStyleBody] scaledFontForFont:[UIFont systemFontOfSize:11.5]];
        _sub.adjustsFontForContentSizeCategory = YES;
        _sub.textColor = C_DIM;
        _sub.lineBreakMode = NSLineBreakByTruncatingMiddle;
        _sub.translatesAutoresizingMaskIntoConstraints = NO;
        _sizeLbl = [UILabel new];
        _sizeLbl.font = [UIFont systemFontOfSize:12];
        _sizeLbl.textColor = C_MUTED;
        _sizeLbl.textAlignment = NSTextAlignmentRight;
        _sizeLbl.translatesAutoresizingMaskIntoConstraints = NO;
        [_sizeLbl setContentHuggingPriority:UILayoutPriorityRequired forAxis:UILayoutConstraintAxisHorizontal];
        [_sizeLbl setContentCompressionResistancePriority:UILayoutPriorityRequired forAxis:UILayoutConstraintAxisHorizontal];
        [self.contentView addSubview:_badge];
        [self.contentView addSubview:_name];
        [self.contentView addSubview:_sub];
        [self.contentView addSubview:_sizeLbl];
        [NSLayoutConstraint activateConstraints:@[
            [_badge.leadingAnchor constraintEqualToAnchor:self.contentView.leadingAnchor constant:12],
            [_badge.centerYAnchor constraintEqualToAnchor:self.contentView.centerYAnchor],
            [_badge.widthAnchor constraintEqualToConstant:30],
            [_badge.heightAnchor constraintEqualToConstant:30],
            [_name.leadingAnchor constraintEqualToAnchor:_badge.trailingAnchor constant:10],
            [_name.topAnchor constraintEqualToAnchor:self.contentView.topAnchor constant:9],
            [_name.trailingAnchor constraintLessThanOrEqualToAnchor:_sizeLbl.leadingAnchor constant:-8],
            [_sub.leadingAnchor constraintEqualToAnchor:_name.leadingAnchor],
            [_sub.topAnchor constraintEqualToAnchor:_name.bottomAnchor constant:2],
            [_sub.trailingAnchor constraintLessThanOrEqualToAnchor:_sizeLbl.leadingAnchor constant:-8],
            [_sub.bottomAnchor constraintEqualToAnchor:self.contentView.bottomAnchor constant:-9],
            [_sizeLbl.trailingAnchor constraintEqualToAnchor:self.contentView.trailingAnchor constant:-12],
            [_sizeLbl.centerYAnchor constraintEqualToAnchor:self.contentView.centerYAnchor],
        ]];
    }
    return self;
}

- (void)configureWithEntry:(NSDictionary *)e searching:(BOOL)searching {
    if ([e[@"isNote"] boolValue]) {
        self.badge.text = @"空";
        self.badge.backgroundColor = C_BADGE_GRAY;
        self.name.text = e[@"name"];
        self.sub.text = @"";
        self.sizeLbl.text = @"";
        self.selectionStyle = UITableViewCellSelectionStyleNone;
        return;
    }
    self.selectionStyle = UITableViewCellSelectionStyleDefault;
    if ([e[@"isUp"] boolValue]) {
        self.badge.text = @"↑";
        self.badge.backgroundColor = C_BADGE_GRAY;
        self.name.text = e[@"name"];
        self.sub.text = @"返回上一级";
        self.sizeLbl.text = @"";
        return;
    }
    NSString *ext = entryExt(e[@"name"]);
    BOOL isImg = [@[@"png", @"jpg", @"jpeg", @"gif", @"bmp", @"webp"] containsObject:ext];
    BOOL isTxt = [@[@"txt", @"md", @"json", @"xml", @"log", @"csv", @"html", @"js", @"css", @"py", @"rs", @"kt",
                    @"java", @"c", @"h", @"cpp", @"go", @"sh", @"ini", @"cfg", @"conf", @"yml", @"yaml", @"toml"] containsObject:ext];
    NSString *code;
    UIColor *col;
    if ([e[@"dir"] boolValue]) { code = @"夹"; col = C_AMBER; }
    else if (isImg) { code = @"图"; col = C_GREEN; }
    else if (isTxt) { code = @"文"; col = C_BLUE; }
    else { code = @"二"; col = C_BADGE_GRAY; }
    self.badge.text = code;
    self.badge.backgroundColor = col;
    self.name.text = e[@"name"];
    BOOL dir = [e[@"dir"] boolValue];
    if (searching) {
        NSString *p = e[@"path"] ?: @"";
        if (dir) {
            while ([p hasSuffix:@"/"]) p = [p substringToIndex:p.length - 1];
            self.sub.text = [NSString stringWithFormat:@"文件夹 · /%@", p];
        } else {
            NSRange slash = [p rangeOfString:@"/" options:NSBackwardsSearch];
            NSString *folder = slash.location != NSNotFound ? [p substringToIndex:slash.location] : @"";
            self.sub.text = [NSString stringWithFormat:@"/%@", folder];
        }
    } else {
        NSString *p = e[@"path"] ?: @"";
        NSRange slash = [p rangeOfString:@"/" options:NSBackwardsSearch];
        NSString *folder = slash.location != NSNotFound ? [p substringToIndex:slash.location] : @"";
        self.sub.text = dir ? @"文件夹" : (folder.length ? [@"/" stringByAppendingString:folder] : @"根目录");
    }
    self.sizeLbl.text = dir ? @"" : FKHuman([e[@"size"] unsignedLongLongValue]);
}
@end

// ======================= preview view controllers =======================

@interface FKTextPreviewVC : UIViewController
@property (nonatomic, copy) NSString *bodyText;
@property (nonatomic, assign) BOOL mono;
@property (nonatomic, copy) void (^onSave)(void);
@end

@implementation FKTextPreviewVC
- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = C_PANEL;
    self.navigationItem.leftBarButtonItem = [[UIBarButtonItem alloc] initWithTitle:@"关闭" style:UIBarButtonItemStylePlain target:self action:@selector(close)];
    self.navigationItem.rightBarButtonItem = [[UIBarButtonItem alloc] initWithTitle:@"另存为…" style:UIBarButtonItemStylePlain target:self action:@selector(save)];
    if (self.mono) {
        UIScrollView *sv = [UIScrollView new];
        sv.translatesAutoresizingMaskIntoConstraints = NO;
        sv.alwaysBounceHorizontal = YES;
        sv.alwaysBounceVertical = YES;
        sv.backgroundColor = C_PANEL;
        [self.view addSubview:sv];
        UILabel *l = mkLabel(self.bodyText, 11.5, C_FG, NO);
        l.font = [UIFont monospacedSystemFontOfSize:11.5 weight:UIFontWeightRegular];
        l.numberOfLines = 0;
        l.lineBreakMode = NSLineBreakByClipping;
        [sv addSubview:l];
        UILayoutGuide *cg = sv.contentLayoutGuide;
        [NSLayoutConstraint activateConstraints:@[
            [sv.topAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.topAnchor],
            [sv.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
            [sv.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
            [sv.bottomAnchor constraintEqualToAnchor:self.view.bottomAnchor],
            [l.topAnchor constraintEqualToAnchor:cg.topAnchor constant:10],
            [l.leadingAnchor constraintEqualToAnchor:cg.leadingAnchor constant:14],
            [l.trailingAnchor constraintEqualToAnchor:cg.trailingAnchor constant:-14],
            [l.bottomAnchor constraintEqualToAnchor:cg.bottomAnchor constant:-14],
        ]];
    } else {
        UITextView *tv = [UITextView new];
        tv.translatesAutoresizingMaskIntoConstraints = NO;
        tv.editable = NO;
        tv.selectable = YES;
        tv.font = [UIFont systemFontOfSize:13];
        tv.textColor = C_FG;
        tv.backgroundColor = C_PANEL;
        tv.textContainerInset = UIEdgeInsetsMake(10, 10, 14, 10);
        tv.text = self.bodyText;
        tv.alwaysBounceVertical = YES;
        [self.view addSubview:tv];
        [NSLayoutConstraint activateConstraints:@[
            [tv.topAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.topAnchor],
            [tv.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
            [tv.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
            [tv.bottomAnchor constraintEqualToAnchor:self.view.bottomAnchor],
        ]];
    }
}
- (void)close {
    [self.navigationController dismissViewControllerAnimated:YES completion:nil];
}
- (void)save {
    void (^cb)(void) = self.onSave;
    [self.navigationController dismissViewControllerAnimated:YES completion:^{ if (cb) cb(); }];
}
@end

@interface FKImagePreviewVC : UIViewController
@property (nonatomic, strong) UIImage *image;
@property (nonatomic, copy) NSString *subtitleText;
@property (nonatomic, copy) void (^onSave)(void);
@end

@implementation FKImagePreviewVC
- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = C_PANEL;
    self.navigationItem.leftBarButtonItem = [[UIBarButtonItem alloc] initWithTitle:@"关闭" style:UIBarButtonItemStylePlain target:self action:@selector(close)];
    self.navigationItem.rightBarButtonItem = [[UIBarButtonItem alloc] initWithTitle:@"另存为…" style:UIBarButtonItemStylePlain target:self action:@selector(save)];
    UILabel *sub = mkLabel(self.subtitleText, 12, C_MUTED, NO);
    sub.textAlignment = NSTextAlignmentCenter;
    UIImageView *iv = [[UIImageView alloc] initWithImage:self.image];
    iv.contentMode = UIViewContentModeScaleAspectFit;
    iv.translatesAutoresizingMaskIntoConstraints = NO;
    [self.view addSubview:sub];
    [self.view addSubview:iv];
    [NSLayoutConstraint activateConstraints:@[
        [sub.topAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.topAnchor constant:10],
        [sub.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor constant:12],
        [sub.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor constant:-12],
        [iv.topAnchor constraintEqualToAnchor:sub.bottomAnchor constant:8],
        [iv.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor constant:8],
        [iv.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor constant:-8],
        [iv.bottomAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.bottomAnchor constant:-8],
    ]];
}
- (void)close {
    [self.navigationController dismissViewControllerAnimated:YES completion:nil];
}
- (void)save {
    void (^cb)(void) = self.onSave;
    [self.navigationController dismissViewControllerAnimated:YES completion:^{ if (cb) cb(); }];
}
@end

// ======================= root view controller =======================

typedef NS_ENUM(NSInteger, FKPickerMode) {
    PICK_NONE = 0,
    PICK_FILES,
    PICK_FOLDER,
    PICK_ARCHIVE,
    PICK_EXTRACT_DIR,
    PICK_EXPORT,
};

typedef NS_ENUM(NSInteger, FKExportKind) {
    EXPORT_NONE = 0,
    EXPORT_COMPRESSED,
    EXPORT_ENTRY,
};

@interface FKRootVC ()
// shared state
@property (nonatomic, assign) BOOL busy;
@property (nonatomic, assign) BOOL cancelableWork;
// atomic: written on the main thread, polled from background worker blocks
@property (atomic, assign) BOOL cancelRequested;
@property (nonatomic, assign) UIBackgroundTaskIdentifier bgTask;
@property (nonatomic, assign) BOOL wantBookmark;
@property (nonatomic, copy) NSString *lastReport;
@property (nonatomic, assign) FKPickerMode pickerMode;
@property (nonatomic, assign) FKExportKind exportKind;
// compress state
@property (nonatomic, strong) NSMutableArray<NSDictionary *> *picked;
@property (nonatomic, assign) NSInteger fmtIdx;
@property (nonatomic, assign) NSInteger stratIdx;
@property (nonatomic, copy) NSString *pendingOutPath;
@property (nonatomic, copy) NSString *pendingOutTitle;
@property (nonatomic, strong) NSDictionary *pendingRes;
@property (nonatomic, assign) NSInteger pendingStratIdx;
@property (nonatomic, copy) NSString *pendingEntryName;
@property (nonatomic, copy) NSString *pendingEntryCleanupPath;
@property (nonatomic, assign) uint64_t pendingEntrySize;
// browse state
@property (nonatomic, strong) NSMutableArray<NSDictionary *> *entries;
@property (nonatomic, strong) NSMutableArray<NSDictionary *> *shown;
@property (nonatomic, copy) NSString *arcPath;
@property (nonatomic, copy) NSString *arcName;
@property (nonatomic, copy) NSString *arcPw;
@property (nonatomic, copy) NSString *arcFormat;
@property (nonatomic, copy) NSString *arcCwd;
@property (nonatomic, copy) NSString *searchQuery;
@property (nonatomic, assign) NSInteger sortMode;
@property (nonatomic, strong) NSData *pendingRecentBookmark;
@property (nonatomic, assign) BOOL recentRemembered;

// views
@property (nonatomic, strong) UIView *tabBar;
@property (nonatomic, strong) UIScrollView *compressScroll;
@property (nonatomic, strong) UIView *pageBrowse;
@property (nonatomic, strong) UIButton *tabCompress;
@property (nonatomic, strong) UIButton *tabBrowse;

@property (nonatomic, strong) UIButton *btnFiles;
@property (nonatomic, strong) UIButton *btnFolder;
@property (nonatomic, strong) UIButton *btnClear;
@property (nonatomic, strong) UILabel *tvInputs;
@property (nonatomic, strong) NSMutableArray<UIButton *> *fmtChips;
@property (nonatomic, strong) NSMutableArray<UIButton *> *stratChips;
@property (nonatomic, strong) UITextField *pwField;
@property (nonatomic, strong) UIButton *btnCompress;
@property (nonatomic, strong) UIButton *menuBtn;
@property (nonatomic, strong) UIProgressView *pbCompress;
@property (nonatomic, strong) UILabel *tvCompressStatus;

@property (nonatomic, strong) UIButton *btnOpenArc;
@property (nonatomic, strong) UILabel *tvArcInfo;
@property (nonatomic, strong) UITextField *searchField;
@property (nonatomic, strong) UIButton *btnSort;
@property (nonatomic, strong) UIStackView *recentStack;
@property (nonatomic, strong) UITableView *entriesTable;
@property (nonatomic, strong) UIButton *btnExtract;
@property (nonatomic, strong) UIButton *btnTest;
@property (nonatomic, strong) UIButton *btnCancel;
@property (nonatomic, strong) UIProgressView *pbBrowse;
@property (nonatomic, strong) UILabel *tvBrowseStatus;
@end

@implementation FKRootVC

/// Private working directory for staging copies (picked/, arc/, out_*, ex_*, test_*, save_*).
/// Wiped on every launch so crashed / killed runs never leave invisible leftovers behind.
- (NSString *)cacheDir {
    NSString *c = [NSSearchPathForDirectoriesInDomains(NSCachesDirectory, NSUserDomainMask, YES) firstObject];
    return [c stringByAppendingPathComponent:@"fk"];
}

- (void)cleanupWorkDir {
    NSFileManager *fm = [NSFileManager defaultManager];
    [fm removeItemAtPath:[self cacheDir] error:NULL];
    [fm createDirectoryAtPath:[self cacheDir] withIntermediateDirectories:YES attributes:nil error:NULL];
}

- (unsigned long long)freeDiskSpace {
    NSDictionary *a = [[NSFileManager defaultManager] attributesOfFileSystemForPath:NSHomeDirectory() error:NULL];
    return [a[NSFileSystemFreeSize] unsignedLongLongValue];
}

/// Keep the screen on and ask iOS for extra background time while a long task runs.
- (void)beginLongTask {
    if (self.bgTask == UIBackgroundTaskInvalid) {
        __weak typeof(self) ws = self;
        self.bgTask = [[UIApplication sharedApplication] beginBackgroundTaskWithName:@"fk-work" expirationHandler:^{
            dispatch_async(dispatch_get_main_queue(), ^{ [ws endLongTask]; });
        }];
    }
    [UIApplication sharedApplication].idleTimerDisabled = YES;
}

- (void)endLongTask {
    if (self.bgTask != UIBackgroundTaskInvalid) {
        [[UIApplication sharedApplication] endBackgroundTask:self.bgTask];
        self.bgTask = UIBackgroundTaskInvalid;
    }
    [UIApplication sharedApplication].idleTimerDisabled = NO;
}

/// Present a modal only when nothing else is being presented/dismissed. UIKit silently drops a
/// second presentViewController and never calls the dropped controller's delegate — which used
/// to leave `busy` stuck at YES forever (export / password / preview prompts).
- (void)presentModal:(UIViewController *)vc retries:(NSInteger)retries failure:(void (^ _Nullable)(void))failure {
    if (self.presentedViewController == nil && !self.isBeingDismissed) {
        [self presentViewController:vc animated:YES completion:nil];
        return;
    }
    if (retries <= 0) {
        if (failure) failure();
        return;
    }
    __weak typeof(self) ws = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.12 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
        [ws presentModal:vc retries:retries - 1 failure:failure];
    });
}

- (UIStatusBarStyle)preferredStatusBarStyle {
    return UIStatusBarStyleLightContent;
}

// ======================= lifecycle =======================

- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = C_BG;
    self.picked = [NSMutableArray array];
    self.entries = [NSMutableArray array];
    self.shown = [NSMutableArray array];
    self.fmtChips = [NSMutableArray array];
    self.stratChips = [NSMutableArray array];
    self.fmtIdx = 0;
    self.stratIdx = 0;
    self.arcCwd = @"";
    self.arcPw = @"";
    self.arcFormat = @"";
    self.arcName = @"";
    self.searchQuery = @"";
    self.sortMode = 0;
    self.pickerMode = PICK_NONE;
    self.exportKind = EXPORT_NONE;
    self.bgTask = UIBackgroundTaskInvalid;
    [self cleanupWorkDir];

    [self buildHeaderAndTabs];
    [self buildCompressPage];
    [self buildBrowsePage];
    [self showTab:0];
    [self refreshPicked];
    [self refreshSortLabel];
    [self refreshRecentUI];
    [self setBusy:NO];

    [[NSNotificationCenter defaultCenter] addObserver:self selector:@selector(searchChanged:)
                                                 name:UITextFieldTextDidChangeNotification object:self.searchField];
    [[NSNotificationCenter defaultCenter] addObserver:self selector:@selector(keyboardChanged:)
                                                 name:UIKeyboardWillChangeFrameNotification object:nil];
    [[NSNotificationCenter defaultCenter] addObserver:self selector:@selector(keyboardChanged:)
                                                 name:UIKeyboardWillHideNotification object:nil];
    [[NSNotificationCenter defaultCenter] addObserver:self selector:@selector(fkOpenURLNotification:)
                                                 name:@"FKOpenURLNotification" object:nil];
    UITapGestureRecognizer *tap = [[UITapGestureRecognizer alloc] initWithTarget:self action:@selector(fkDismissKeyboard:)];
    tap.cancelsTouchesInView = NO;
    [self.view addGestureRecognizer:tap];
}

- (void)fkDismissKeyboard:(UITapGestureRecognizer *)g { [self.view endEditing:YES]; }

- (void)keyboardChanged:(NSNotification *)n {
    if (n.name == UIKeyboardWillHideNotification) {
        self.compressScroll.contentInset = UIEdgeInsetsZero;
        self.compressScroll.scrollIndicatorInsets = UIEdgeInsetsZero;
        return;
    }
    CGRect kb = [n.userInfo[UIKeyboardFrameEndUserInfoKey] CGRectValue];
    CGRect inView = [self.view convertRect:kb fromView:nil];
    CGFloat overlap = MAX(0, CGRectGetMaxY(self.compressScroll.frame) - CGRectGetMinY(inView));
    UIEdgeInsets in = UIEdgeInsetsMake(0, 0, overlap, 0);
    self.compressScroll.contentInset = in;
    self.compressScroll.scrollIndicatorInsets = in;
    if (self.pwField.isFirstResponder) {
        CGRect r = CGRectInset([self.pwField convertRect:self.pwField.bounds toView:self.compressScroll], 0, -16);
        [self.compressScroll scrollRectToVisible:r animated:YES];
    }
}

- (void)fkOpenURLNotification:(NSNotification *)n {
    NSURL *u = [n object];
    if (![u isKindOfClass:[NSURL class]]) return;
    __weak typeof(self) ws = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.35 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
        [ws showTab:1];
        [ws openArchiveURL:u];
    });
}

- (void)didReceiveMemoryWarning {
    [super didReceiveMemoryWarning];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{ FKDropCaches(); });
}

- (void)viewDidAppear:(BOOL)animated {
    [super viewDidAppear:animated];
    static BOOL shown = NO;
    if (shown) return;
    shown = YES;
    NSString *report = FKCrashReadAndClear();
    if (report.length > 0) {
        if (report.length > 6000) report = [[report substringToIndex:6000] stringByAppendingString:@"\n…（已截断）"];
        [self showCrashReport:report];
    }
}

- (void)showCrashReport:(NSString *)report {
    UIAlertController *ac = [UIAlertController alertControllerWithTitle:@"上次运行崩溃了" message:report preferredStyle:UIAlertControllerStyleAlert];
    [ac addAction:[UIAlertAction actionWithTitle:@"复制报告" style:UIAlertActionStyleDefault handler:^(UIAlertAction *a) {
        UIPasteboard.generalPasteboard.string = report;
        [self toast:@"已复制，可粘贴发给开发者"];
    }]];
    [ac addAction:[UIAlertAction actionWithTitle:@"关闭" style:UIAlertActionStyleCancel handler:nil]];
    [self presentModal:ac retries:60 failure:nil];
}

- (void)dealloc {
    [[NSNotificationCenter defaultCenter] removeObserver:self];
    if (self.bgTask != UIBackgroundTaskInvalid) [[UIApplication sharedApplication] endBackgroundTask:self.bgTask];
    [UIApplication sharedApplication].idleTimerDisabled = NO;
    // never block the main thread on the SESSION lock: close on a background queue
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{ FKClose(); });
}

// ======================= header / tabs =======================

- (void)buildHeaderAndTabs {
    UIView *header = [UIView new];
    header.backgroundColor = C_BLUE;
    header.translatesAutoresizingMaskIntoConstraints = NO;
    [self.view addSubview:header];

    NSString *iconPath = [[NSBundle mainBundle] pathForResource:@"Icon-60@3x" ofType:@"png"];
    UIImage *iconImg = iconPath ? [UIImage imageWithContentsOfFile:iconPath] : [UIImage imageNamed:@"Icon-60@3x.png"];
    UIImageView *icon = [[UIImageView alloc] initWithImage:iconImg];
    icon.layer.cornerRadius = 7;
    icon.layer.masksToBounds = YES;
    icon.translatesAutoresizingMaskIntoConstraints = NO;
    [header addSubview:icon];

    UILabel *title = mkLabel(@"Fuck压缩", 18, UIColor.whiteColor, YES);
    title.numberOfLines = 1;
    [header addSubview:title];

    UILabel *ver = mkLabel([@"v" stringByAppendingString:FKVersion()], 12, C_HDR_SUB, NO);
    ver.numberOfLines = 1;
    [ver setContentHuggingPriority:UILayoutPriorityRequired forAxis:UILayoutConstraintAxisHorizontal];
    [header addSubview:ver];

    UIButton *menu = [UIButton buttonWithType:UIButtonTypeCustom];
    [menu setTitle:@"⋮" forState:UIControlStateNormal];
    [menu setTitleColor:UIColor.whiteColor forState:UIControlStateNormal];
    [menu setTitleColor:[C_HDR_SUB colorWithAlphaComponent:0.5] forState:UIControlStateDisabled];
    menu.titleLabel.font = [UIFont systemFontOfSize:22];
    menu.translatesAutoresizingMaskIntoConstraints = NO;
    menu.accessibilityLabel = @"更多";
    [menu addTarget:self action:@selector(showOverflowMenu:) forControlEvents:UIControlEventTouchUpInside];
    self.menuBtn = menu;
    [header addSubview:menu];

    self.tabBar = [UIView new];
    self.tabBar.backgroundColor = C_PANEL;
    self.tabBar.translatesAutoresizingMaskIntoConstraints = NO;
    [self.view addSubview:self.tabBar];
    UIView *line = [UIView new];
    line.backgroundColor = C_LINE;
    line.translatesAutoresizingMaskIntoConstraints = NO;
    [self.tabBar addSubview:line];

    self.tabCompress = [UIButton buttonWithType:UIButtonTypeCustom];
    [self.tabCompress setTitle:@"压缩" forState:UIControlStateNormal];
    [self.tabCompress addTarget:self action:@selector(tabCompressTapped) forControlEvents:UIControlEventTouchUpInside];
    self.tabCompress.translatesAutoresizingMaskIntoConstraints = NO;
    self.tabBrowse = [UIButton buttonWithType:UIButtonTypeCustom];
    [self.tabBrowse setTitle:@"浏览 · 解压" forState:UIControlStateNormal];
    [self.tabBrowse addTarget:self action:@selector(tabBrowseTapped) forControlEvents:UIControlEventTouchUpInside];
    self.tabBrowse.translatesAutoresizingMaskIntoConstraints = NO;
    [self.tabBar addSubview:self.tabCompress];
    [self.tabBar addSubview:self.tabBrowse];

    [NSLayoutConstraint activateConstraints:@[
        [header.topAnchor constraintEqualToAnchor:self.view.topAnchor],
        [header.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
        [header.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
        [header.bottomAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.topAnchor constant:46],
        [icon.leadingAnchor constraintEqualToAnchor:header.leadingAnchor constant:14],
        [icon.widthAnchor constraintEqualToConstant:30],
        [icon.heightAnchor constraintEqualToConstant:30],
        [icon.bottomAnchor constraintEqualToAnchor:header.bottomAnchor constant:-8],
        [title.leadingAnchor constraintEqualToAnchor:icon.trailingAnchor constant:10],
        [title.centerYAnchor constraintEqualToAnchor:icon.centerYAnchor],
        [ver.leadingAnchor constraintEqualToAnchor:title.trailingAnchor constant:8],
        [ver.centerYAnchor constraintEqualToAnchor:icon.centerYAnchor],
        [menu.trailingAnchor constraintEqualToAnchor:header.trailingAnchor constant:-8],
        [menu.centerYAnchor constraintEqualToAnchor:icon.centerYAnchor],
        [menu.widthAnchor constraintEqualToConstant:44],
        [menu.heightAnchor constraintEqualToConstant:40],

        [self.tabBar.topAnchor constraintEqualToAnchor:header.bottomAnchor],
        [self.tabBar.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
        [self.tabBar.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
        [self.tabBar.heightAnchor constraintEqualToConstant:44],
        [self.tabCompress.topAnchor constraintEqualToAnchor:self.tabBar.topAnchor],
        [self.tabCompress.bottomAnchor constraintEqualToAnchor:self.tabBar.bottomAnchor],
        [self.tabCompress.leadingAnchor constraintEqualToAnchor:self.tabBar.leadingAnchor constant:8],
        [self.tabBrowse.topAnchor constraintEqualToAnchor:self.tabBar.topAnchor],
        [self.tabBrowse.bottomAnchor constraintEqualToAnchor:self.tabBar.bottomAnchor],
        [self.tabBrowse.trailingAnchor constraintEqualToAnchor:self.tabBar.trailingAnchor constant:-8],
        [self.tabBrowse.leadingAnchor constraintEqualToAnchor:self.tabCompress.trailingAnchor],
        [self.tabBrowse.widthAnchor constraintEqualToAnchor:self.tabCompress.widthAnchor],
        [line.leadingAnchor constraintEqualToAnchor:self.tabBar.leadingAnchor],
        [line.trailingAnchor constraintEqualToAnchor:self.tabBar.trailingAnchor],
        [line.bottomAnchor constraintEqualToAnchor:self.tabBar.bottomAnchor],
        [line.heightAnchor constraintEqualToConstant:1],
    ]];

    self.compressScroll = [UIScrollView new];
    self.compressScroll.translatesAutoresizingMaskIntoConstraints = NO;
    self.compressScroll.alwaysBounceVertical = YES;
    self.compressScroll.backgroundColor = C_BG;
    self.compressScroll.keyboardDismissMode = UIScrollViewKeyboardDismissModeOnDrag;
    [self.view addSubview:self.compressScroll];
    [NSLayoutConstraint activateConstraints:@[
        [self.compressScroll.topAnchor constraintEqualToAnchor:self.tabBar.bottomAnchor],
        [self.compressScroll.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
        [self.compressScroll.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
        [self.compressScroll.bottomAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.bottomAnchor],
    ]];
}

- (void)showTab:(NSInteger)i {
    BOOL c = (i == 0);
    self.compressScroll.hidden = !c;
    self.pageBrowse.hidden = c;
    [self styleTab:self.tabCompress active:c];
    [self styleTab:self.tabBrowse active:!c];
}

- (void)styleTab:(UIButton *)b active:(BOOL)a {
    [b setTitleColor:a ? C_BLUE : C_MUTED forState:UIControlStateNormal];
    b.titleLabel.font = a ? [UIFont boldSystemFontOfSize:15] : [UIFont systemFontOfSize:15];
}

- (void)tabCompressTapped { [self showTab:0]; }
- (void)tabBrowseTapped { [self showTab:1]; }

// ======================= compress page =======================

- (void)buildCompressPage {
    UIStackView *stack = [UIStackView new];
    stack.axis = UILayoutConstraintAxisVertical;
    stack.spacing = 10;
    stack.alignment = UIStackViewAlignmentFill;
    stack.layoutMargins = UIEdgeInsetsMake(12, 12, 16, 12);
    stack.layoutMarginsRelativeArrangement = YES;
    stack.translatesAutoresizingMaskIntoConstraints = NO;
    [self.compressScroll addSubview:stack];
    UILayoutGuide *cg = self.compressScroll.contentLayoutGuide;
    [NSLayoutConstraint activateConstraints:@[
        [stack.topAnchor constraintEqualToAnchor:cg.topAnchor],
        [stack.leadingAnchor constraintEqualToAnchor:cg.leadingAnchor],
        [stack.trailingAnchor constraintEqualToAnchor:cg.trailingAnchor],
        [stack.bottomAnchor constraintEqualToAnchor:cg.bottomAnchor constant:-16],
        [stack.widthAnchor constraintEqualToAnchor:self.compressScroll.frameLayoutGuide.widthAnchor],
    ]];

    // ---- inputs card ----
    UIStackView *c1 = mkCard();
    [c1 addArrangedSubview:mkLabel(@"要压缩的内容", 13, C_MUTED, YES)];
    UIStackView *row = mkRow(8);
    self.btnFiles = mkSmallBtn(@"添加文件");
    [self.btnFiles addTarget:self action:@selector(pickFiles) forControlEvents:UIControlEventTouchUpInside];
    self.btnFolder = mkSmallBtn(@"添加文件夹");
    [self.btnFolder addTarget:self action:@selector(pickFolder) forControlEvents:UIControlEventTouchUpInside];
    self.btnClear = mkSmallBtn(@"清空");
    [self.btnClear addTarget:self action:@selector(onClearClicked) forControlEvents:UIControlEventTouchUpInside];
    [row addArrangedSubview:self.btnFiles];
    [row addArrangedSubview:self.btnFolder];
    [row addArrangedSubview:self.btnClear];
    addRowSpacer(row);
    [c1 addArrangedSubview:row];
    self.tvInputs = mkLabel(@"还没有选择要压缩的文件或文件夹", 12.5, C_DIM, NO);
    [c1 addArrangedSubview:self.tvInputs];
    [stack addArrangedSubview:c1];

    // ---- options card ----
    UIStackView *c2 = mkCard();
    [c2 addArrangedSubview:mkLabel(@"压缩格式", 12.5, C_MUTED, NO)];
    UIStackView *fmtRow = mkRow(8);
    NSArray<NSString *> *fmtLabels = @[@".fuck 自研", @".zip", @".tar.gz"];
    for (NSInteger i = 0; i < (NSInteger)fmtLabels.count; i++) {
        UIButton *b = mkChip(fmtLabels[(NSUInteger)i]);
        b.tag = 100 + i;
        [b addTarget:self action:@selector(fmtTapped:) forControlEvents:UIControlEventTouchUpInside];
        [self.fmtChips addObject:b];
        [fmtRow addArrangedSubview:b];
    }
    addRowSpacer(fmtRow);
    [c2 addArrangedSubview:fmtRow];

    [c2 addArrangedSubview:mkLabel(@"压缩方式", 12.5, C_MUTED, NO)];
    UIStackView *stratRow = mkRow(6);
    stratRow.distribution = UIStackViewDistributionFillEqually;
    NSArray<NSString *> *stratLabels = @[@"均衡·推荐", @"极限", @"快一点", @"不压缩"];
    for (NSInteger i = 0; i < (NSInteger)stratLabels.count; i++) {
        UIButton *b = mkChip(stratLabels[(NSUInteger)i]);
        b.tag = 200 + i;
        b.contentEdgeInsets = UIEdgeInsetsMake(7, 4, 7, 4);
        [b addTarget:self action:@selector(stratTapped:) forControlEvents:UIControlEventTouchUpInside];
        [self.stratChips addObject:b];
        [stratRow addArrangedSubview:b];
    }
    [c2 addArrangedSubview:stratRow];

    [c2 addArrangedSubview:mkLabel(@"密码（可选，仅 .fuck 支持加密）", 12.5, C_MUTED, NO)];
    self.pwField = [UITextField new];
    styleField(self.pwField);
    self.pwField.secureTextEntry = YES;
    self.pwField.textContentType = UITextContentTypePassword;
    self.pwField.placeholder = @"留空即不加密";
    [c2 addArrangedSubview:self.pwField];
    [self.pwField.heightAnchor constraintEqualToConstant:38].active = YES;
    [c2 addArrangedSubview:mkLabel(@"提示：所选内容会先复制到应用缓存再压缩，临时空间约需等于原始大小。", 11.5, C_DIM, NO)];
    [stack addArrangedSubview:c2];

    // ---- action card ----
    UIStackView *c3 = mkCard();
    self.btnCompress = mkBigBtn(@"开始压缩");
    [self.btnCompress addTarget:self action:@selector(onCompressClicked) forControlEvents:UIControlEventTouchUpInside];
    [c3 addArrangedSubview:self.btnCompress];
    self.pbCompress = [[UIProgressView alloc] initWithProgressViewStyle:UIProgressViewStyleDefault];
    self.pbCompress.translatesAutoresizingMaskIntoConstraints = NO;
    self.pbCompress.progressTintColor = C_BLUE;
    self.pbCompress.trackTintColor = C_LINE;
    self.pbCompress.hidden = YES;
    self.pbCompress.progress = 0;
    [c3 addArrangedSubview:self.pbCompress];
    [self.pbCompress.heightAnchor constraintEqualToConstant:8].active = YES;
    self.tvCompressStatus = mkLabel(@"选择文件/文件夹，选好格式和方式后点「开始压缩」", 12.5, C_MUTED, NO);
    [c3 addArrangedSubview:self.tvCompressStatus];
    [stack addArrangedSubview:c3];

    styleChips(self.fmtChips, self.fmtIdx);
    styleChips(self.stratChips, self.stratIdx);
}

- (void)fmtTapped:(UIButton *)b {
    if (self.busy) return;
    self.fmtIdx = b.tag - 100;
    styleChips(self.fmtChips, self.fmtIdx);
    // keep any typed password: the field is only disabled for non-.fuck so pressing
    // 开始压缩 shows the "密码只支持 .fuck" warning instead of silently dropping it
    self.pwField.enabled = (self.fmtIdx == 0);
    self.pwField.backgroundColor = self.pwField.enabled ? C_SOFT : hexc(0xE9EDF1);
    [self refreshStratChipsEnabled];
}

- (void)stratTapped:(UIButton *)b {
    if (self.busy || self.fmtIdx != 0) return;
    self.stratIdx = b.tag - 200;
    styleChips(self.stratChips, self.stratIdx);
}

/// The four compression strategies only exist for .fuck (zip is always Deflate-9, tar.gz is
/// always gzip-9), so they are disabled for the other formats instead of pretending to work.
- (void)refreshStratChipsEnabled {
    BOOL en = (self.fmtIdx == 0) && !self.busy;
    styleChipsEnabled(self.stratChips, en);
}

- (void)refreshPicked {
    if (self.picked.count == 0) {
        self.tvInputs.text = @"还没有选择要压缩的文件或文件夹";
        self.tvInputs.textColor = C_DIM;
        return;
    }
    NSMutableString *sb = [NSMutableString stringWithFormat:@"已选 %lu 项：", (unsigned long)self.picked.count];
    NSUInteger lim = MIN(self.picked.count, (NSUInteger)6);
    for (NSUInteger i = 0; i < lim; i++) {
        NSDictionary *it = self.picked[i];
        [sb appendFormat:@"\n · %@%@", it[@"name"], [it[@"isTree"] boolValue] ? @"（文件夹）" : @""];
    }
    if (self.picked.count > 6) [sb appendFormat:@"\n … 还有 %lu 项", (unsigned long)(self.picked.count - 6)];
    self.tvInputs.text = sb;
    self.tvInputs.textColor = C_FG;
}

- (BOOL)pickedHasSrc:(NSString *)src {
    if (src.length == 0) return NO;
    for (NSDictionary *it in self.picked) if ([it[@"src"] isEqualToString:src]) return YES;
    return NO;
}

/// After a compression finishes (saved or cancelled) the staged copies are no longer needed.
- (void)clearPickedAfterCompress {
    [self.picked removeAllObjects];
    [[NSFileManager defaultManager] removeItemAtPath:[[self cacheDir] stringByAppendingPathComponent:@"picked"] error:NULL];
    [self refreshPicked];
}

- (void)onClearClicked {
    if (self.busy) { [self toast:@"有任务正在进行中，请稍候…"]; return; }
    [self.picked removeAllObjects];
    [[NSFileManager defaultManager] removeItemAtPath:[[self cacheDir] stringByAppendingPathComponent:@"picked"] error:NULL];
    [self refreshPicked];
}

- (void)pickFiles {
    if (self.busy) return;
    // open-in-place (asCopy:NO): selectable because Info.plist sets LSSupportsOpeningDocumentsInPlace
    // and declares the document types (public.item / public.folder / ...). Copy mode (asCopy:YES)
    // made the picker crash on device, so stay on the mode that already presented fine.
    // UTTypeData = regular files of any type (folders are NOT included; UTTypeItem allowed them)
    UIDocumentPickerViewController *p = [[UIDocumentPickerViewController alloc] initForOpeningContentTypes:@[UTTypeData] asCopy:NO];
    p.allowsMultipleSelection = YES;
    p.delegate = self;
    self.pickerMode = PICK_FILES;
    [self presentModal:p retries:40 failure:^{ [self toast:@"无法打开文件选择器，请重试"]; }];
}

- (void)pickFolder {
    if (self.busy) return;
    UIDocumentPickerViewController *p = [[UIDocumentPickerViewController alloc] initForOpeningContentTypes:@[UTTypeFolder] asCopy:NO];
    p.allowsMultipleSelection = NO;
    p.delegate = self;
    self.pickerMode = PICK_FOLDER;
    [self presentModal:p retries:40 failure:^{ [self toast:@"无法打开文件夹选择器，请重试"]; }];
}

// ======================= compress flow =======================

- (void)onCompressClicked {
    if (self.busy) return;
    if (self.picked.count == 0) { [self toast:@"先添加要压缩的文件或文件夹"]; return; }
    // pre-flight: total input size and free space (core holds the input + output in memory)
    NSFileManager *fm = [NSFileManager defaultManager];
    unsigned long long total = 0;
    for (NSDictionary *it in self.picked) {
        NSString *p = it[@"path"];
        BOOL isDir = NO;
        if ([fm fileExistsAtPath:p isDirectory:&isDir] && isDir) {
            NSDirectoryEnumerator *en = [fm enumeratorAtPath:p];
            for (NSString *rel in en) {
                NSDictionary *at = [en fileAttributes];
                if (![at[NSFileType] isEqual:NSFileTypeDirectory]) total += [at[NSFileSize] unsignedLongLongValue];
            }
        } else {
            total += [[fm attributesOfItemAtPath:p error:NULL][NSFileSize] unsignedLongLongValue];
        }
    }
    unsigned long long freeB = [self freeDiskSpace];
    unsigned long long need = total * 2 + (64ULL << 20);
    if (freeB > 0 && freeB < need) {
        [self showErrorAlert:@"存储空间不足"
                      message:[NSString stringWithFormat:@"压缩约需 %@ 临时空间（当前可用 %@）。请清理空间或减少所选内容。",
                               FKHuman(need), FKHuman(freeB)]];
        return;
    }
    if (total > (300ULL << 20)) {
        UIAlertController *ac = [UIAlertController alertControllerWithTitle:@"内容较大"
                                                                    message:[NSString stringWithFormat:@"所选内容共 %@。手机内存有限，超过约 300 MB 时可能因内存不足被系统终止；建议分批压缩。仍要继续吗？", FKHuman(total)]
                                                             preferredStyle:UIAlertControllerStyleAlert];
        [ac addAction:[UIAlertAction actionWithTitle:@"取消" style:UIAlertActionStyleCancel handler:nil]];
        __weak typeof(self) ws = self;
        [ac addAction:[UIAlertAction actionWithTitle:@"继续" style:UIAlertActionStyleDefault handler:^(UIAlertAction *a) { [ws doCompressClicked]; }]];
        [self presentModal:ac retries:40 failure:nil];
        return;
    }
    [self doCompressClicked];
}

- (void)doCompressClicked {
    NSArray<NSString *> *fmtNames = @[@"fuck", @"zip", @"tgz"];
    NSInteger fi = MIN(MAX(self.fmtIdx, 0), (NSInteger)fmtNames.count - 1);
    NSString *fmt = fmtNames[(NSUInteger)fi];
    NSString *pw = self.pwField.text ?: @"";
    if (pw.length > 0 && ![fmt isEqualToString:@"fuck"]) { [self toast:@"密码只支持 .fuck 格式，请改格式或清空密码"]; return; }
    NSArray<NSString *> *stratNames = @[@"balanced", @"size", @"lzc", @"store"];
    NSInteger si = MIN(MAX(self.stratIdx, 0), (NSInteger)stratNames.count - 1);
    NSString *strat = stratNames[(NSUInteger)si];
    NSString *ext = [fmt isEqualToString:@"fuck"] ? @".fuck" : ([fmt isEqualToString:@"zip"] ? @".zip" : @".tar.gz");
    NSString *base = self.picked[0][@"name"] ?: @"archive";
    if (self.picked.count == 1 && ![self.picked[0][@"isTree"] boolValue]) {
        NSRange dot = [base rangeOfString:@"." options:NSBackwardsSearch];
        if (dot.location != NSNotFound && dot.location > 0) base = [base substringToIndex:dot.location];
    }
    NSString *title = [FKSanitize(base) stringByAppendingString:ext];
    [self startCompressFormat:fmt strategy:strat password:pw title:title stratIdx:si];
}

- (void)startCompressFormat:(NSString *)fmt strategy:(NSString *)strat password:(NSString *)pw
                       title:(NSString *)title stratIdx:(NSInteger)stratIdxSnap {
    NSMutableArray<NSString *> *paths = [NSMutableArray array];
    for (NSDictionary *it in self.picked) [paths addObject:it[@"path"]];
    uint64_t ts = (uint64_t)([[NSDate date] timeIntervalSince1970] * 1000.0);
    // keep the user-facing title as the real file name: the export picker shows the file name
    NSString *outDir = [[self cacheDir] stringByAppendingPathComponent:[NSString stringWithFormat:@"out_%llu", ts]];
    NSString *out = [outDir stringByAppendingPathComponent:title];
    self.cancelableWork = NO;
    [self beginLongTask];
    [self setBusy:YES];
    self.pbCompress.hidden = NO;
    self.pbCompress.progress = 0;
    self.tvCompressStatus.textColor = C_MUTED;
    self.tvCompressStatus.text = @"正在压缩… 0%";
    NSDate *t0 = [NSDate date];
    __weak typeof(self) ws = self;
    FKProgressBlock pb = ^(uint64_t done, uint64_t total) {
        double now = -[t0 timeIntervalSinceNow];
        double pct = total > 0 ? (double)done * 100.0 / (double)total : 0;
        double secs = now < 0.05 ? 0.05 : now;
        double speed = (double)done / secs;
        long eta = (total > done && speed > 1024) ? (long)((double)(total - done) / speed) : -1;
        NSString *extra = done == 0 ? @"" : (eta >= 0 ? [NSString stringWithFormat:@" · %@/s · 约剩 %ld 秒", FKHuman((uint64_t)speed), eta]
                                                       : [NSString stringWithFormat:@" · %@/s", FKHuman((uint64_t)speed)]);
        int p = (int)(pct < 0 ? 0 : (pct > 100 ? 100 : pct));
        NSString *txt = [NSString stringWithFormat:@"正在压缩… %d%%%@", p, extra];
        float prog = total > 0 ? (float)((double)done / (double)total) : 0;
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!ws.busy) return;
            ws.pbCompress.progress = prog;
            ws.tvCompressStatus.text = txt;
        });
    };
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        [[NSFileManager defaultManager] createDirectoryAtPath:outDir withIntermediateDirectories:YES attributes:nil error:NULL];
        NSError *err = nil;
        NSDictionary *res = FKCompress(paths, out, fmt, strat, pw, pb, &err);
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!res) {
                ws.pbCompress.hidden = YES;
                [ws endLongTask];
                [ws setBusy:NO];
                NSString *raw = err.localizedDescription ?: @"压缩失败";
                ws.tvCompressStatus.textColor = C_RED;
                ws.tvCompressStatus.text = [@"压缩失败：" stringByAppendingString:FKFriendlyError(raw)];
                [ws showErrorAlert:@"压缩失败" message:raw];
                [[NSFileManager defaultManager] removeItemAtPath:outDir error:NULL];
                return;
            }
            ws.pendingOutPath = outDir;
            ws.pendingOutTitle = title;
            ws.pendingRes = res;
            ws.pendingStratIdx = stratIdxSnap;
            ws.pbCompress.progress = 1.0f;
            ws.tvCompressStatus.textColor = C_MUTED;
            ws.tvCompressStatus.text = @"正在保存到所选位置…";
            [ws presentExportAt:[NSURL fileURLWithPath:out] kind:EXPORT_COMPRESSED];
        });
    });
}

- (void)completeCompressUI {
    NSDictionary *o = self.pendingRes ?: @{};
    long long raw = [o[@"raw"] longLongValue];
    long long out = [o[@"out"] longLongValue];
    long long files = [o[@"files"] longLongValue];
    double secs = [o[@"elapsed_ms"] longLongValue] / 1000.0;
    double ratio = raw > 0 ? (100.0 - (double)out * 100.0 / (double)raw) : 0.0;
    NSString *delta = ratio >= 0 ? [NSString stringWithFormat:@"省 %.1f%%", ratio] : [NSString stringWithFormat:@"增大 %.1f%%", -ratio];
    NSString *codec = [o[@"codec"] isKindOfClass:[NSString class]] ? o[@"codec"] : @"";
    BOOL enc = [o[@"encrypted"] boolValue];
    NSString *line = [NSString stringWithFormat:@"完成 · %lld 个文件 · %@ → %@ · %@ · %.1f 秒%@%@",
                      files, FKHuman((uint64_t)raw), FKHuman((uint64_t)out), delta, secs,
                      codec.length ? [@" · " stringByAppendingString:codec] : @"", enc ? @" · 已加密" : @""];
    NSArray<NSString *> *stratLabels = @[@"均衡（FCM-Lite）", @"极限（FCM）", @"快一点（LZC）", @"不压缩（store）"];
    NSInteger si = MIN(MAX(self.pendingStratIdx, 0), (NSInteger)stratLabels.count - 1);
    NSString *methodLabel = stratLabels[(NSUInteger)si];
    NSString *titleL = self.pendingOutTitle.lowercaseString ?: @"";
    if ([titleL hasSuffix:@".zip"]) methodLabel = @"Deflate（zip，固定级别 9）";
    else if ([titleL hasSuffix:@".tar.gz"]) methodLabel = @"gzip -9（tar.gz）";
    NSString *ratioStr = ratio >= 0 ? [NSString stringWithFormat:@"%.1f%%", ratio] : [NSString stringWithFormat:@"增大 %.1f%%", -ratio];
    NSMutableString *rep = [NSMutableString string];
    [rep appendFormat:@"输出文件：%@\n", self.pendingOutTitle ?: @""];
    [rep appendFormat:@"压缩方式：%@\n", methodLabel];
    [rep appendFormat:@"文件数：%lld\n", files];
    [rep appendFormat:@"原始大小：%@\n", FKHuman((uint64_t)raw)];
    [rep appendFormat:@"压缩后：%@\n", FKHuman((uint64_t)out)];
    [rep appendFormat:@"压缩率：%@\n", ratioStr];
    if (codec.length) [rep appendFormat:@"编码：%@\n", codec];
    [rep appendFormat:@"加密：%@\n", enc ? @"是（XChaCha20-Poly1305 + Argon2id）" : @"否"];
    [rep appendFormat:@"用时：%.1f 秒", secs];
    self.lastReport = rep;
    self.pbCompress.hidden = YES;
    [self setBusy:NO];
    self.tvCompressStatus.textColor = C_GREEN;
    self.tvCompressStatus.text = line;
    [self toast:@"压缩完成"];
    [self cleanupFileLater:self.pendingOutPath];
}

// ======================= document pickers =======================

- (void)presentExportAt:(NSURL *)fileURL kind:(FKExportKind)kind {
    self.exportKind = kind;
    UIDocumentPickerViewController *p = [[UIDocumentPickerViewController alloc] initForExportingURLs:@[fileURL] asCopy:YES];
    p.delegate = self;
    self.pickerMode = PICK_EXPORT;
    __weak typeof(self) ws = self;
    [self presentModal:p retries:40 failure:^{
        ws.pickerMode = PICK_NONE;
        ws.exportKind = EXPORT_NONE;
        if (kind == EXPORT_COMPRESSED) {
            ws.pbCompress.hidden = YES;
            [ws endLongTask];
            [ws setBusy:NO];
            ws.tvCompressStatus.textColor = C_RED;
            ws.tvCompressStatus.text = @"没能打开系统保存框，请重试";
            [ws cleanupFileLater:ws.pendingOutPath];
            ws.pendingOutPath = nil;
        } else {
            ws.pbBrowse.hidden = YES;
            [ws endLongTask];
            [ws setBusy:NO];
            ws.tvBrowseStatus.textColor = C_RED;
            ws.tvBrowseStatus.text = @"没能打开系统保存框，请重试";
            [ws cleanupFileLater:ws.pendingEntryCleanupPath];
            ws.pendingEntryCleanupPath = nil;
        }
    }];
}

- (void)documentPicker:(UIDocumentPickerViewController *)controller didPickDocumentsAtURLs:(NSArray<NSURL *> *)urls {
    @try {
        [self handlePickedURLs:urls];
    } @catch (NSException *ex) {
        self.pickerMode = PICK_NONE;
        self.exportKind = EXPORT_NONE;
        self.pbCompress.hidden = YES;
        self.pbBrowse.hidden = YES;
        self.cancelableWork = NO;
        [self setBusy:NO];
        [self showErrorAlert:@"处理出错" message:[NSString stringWithFormat:@"%@: %@", ex.name, ex.reason]];
    }
}

- (void)handlePickedURLs:(NSArray<NSURL *> *)urls {
    FKPickerMode mode = self.pickerMode;
    self.pickerMode = PICK_NONE;
    switch (mode) {
        case PICK_FILES:
            if (urls.count) [self importPickedURLs:urls isFolder:NO];
            break;
        case PICK_FOLDER:
            if (urls.count) [self importPickedURLs:@[urls.firstObject] isFolder:YES];
            break;
        case PICK_ARCHIVE: {
            NSURL *u = urls.firstObject;
            if (!u) break;
            // The bookmark is created inside openArchiveURL while the security-scoped resource
            // is actually open (creating it before startAccessingSecurityScopedResource yields
            // an unusable bookmark for files outside the sandbox).
            self.pendingRecentBookmark = nil;
            self.recentRemembered = NO;
            self.wantBookmark = YES;
            [self openArchiveURL:u];
            break;
        }
        case PICK_EXTRACT_DIR: {
            NSURL *u = urls.firstObject;
            if (u) [self startExtractTo:u];
            break;
        }
        case PICK_EXPORT:
            [self handleExportFinished:YES];
            break;
        default:
            break;
    }
}

- (void)documentPickerWasCancelled:(UIDocumentPickerViewController *)controller {
    FKPickerMode mode = self.pickerMode;
    self.pickerMode = PICK_NONE;
    if (mode == PICK_EXPORT) [self handleExportFinished:NO];
}

- (void)handleExportFinished:(BOOL)ok {
    FKExportKind kind = self.exportKind;
    self.exportKind = EXPORT_NONE;
    if (kind == EXPORT_COMPRESSED) {
        if (ok) {
            [self completeCompressUI];
        } else {
            self.pbCompress.hidden = YES;
            [self setBusy:NO];
            self.tvCompressStatus.textColor = C_MUTED;
            self.tvCompressStatus.text = @"已取消压缩";
            [self toast:@"已取消压缩"];
            [self cleanupFileLater:self.pendingOutPath];
        }
        [self endLongTask];
        [self clearPickedAfterCompress];
        self.pendingOutPath = nil;
    } else if (kind == EXPORT_ENTRY) {
        [self endLongTask];
        if (ok) {
            NSString *nm = self.pendingEntryName ?: @"文件";
            self.tvBrowseStatus.textColor = C_GREEN;
            self.tvBrowseStatus.text = [NSString stringWithFormat:@"已另存为：%@（%@）", nm, FKHuman(self.pendingEntrySize)];
            [self toast:[NSString stringWithFormat:@"已另存为：%@", nm]];
        } else {
            self.tvBrowseStatus.textColor = C_MUTED;
            self.tvBrowseStatus.text = @"已取消另存";
        }
        // the system export (asCopy:YES) has finished copying by the time the delegate fires
        [self cleanupFileLater:self.pendingEntryCleanupPath];
        self.pendingEntryCleanupPath = nil;
        [self setBusy:NO];
    }
}

- (void)cleanupFileLater:(NSString *)path {
    if (path.length == 0) return;
    NSString *p = [path copy];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(1.5 * NSEC_PER_SEC)),
                   dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
        [[NSFileManager defaultManager] removeItemAtPath:p error:NULL];
    });
}

// ======================= picking inputs (copy into cache staging) =======================

- (void)importPickedURLs:(NSArray<NSURL *> *)urls isFolder:(BOOL)folder {
    if (self.busy) return;
    [self setBusy:YES];
    self.tvCompressStatus.textColor = C_MUTED;
    self.tvCompressStatus.text = @"正在复制到应用缓存…";
    NSMutableArray<NSURL *> *scoped = [NSMutableArray array];
    for (NSURL *u in urls) if ([u startAccessingSecurityScopedResource]) [scoped addObject:u];
    NSString *pickedDir = [[self cacheDir] stringByAppendingPathComponent:@"picked"];
    __weak typeof(self) ws = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        NSFileManager *fm = [NSFileManager defaultManager];
        [fm createDirectoryAtPath:pickedDir withIntermediateDirectories:YES attributes:nil error:NULL];
        NSMutableArray<NSDictionary *> *added = [NSMutableArray array];
        NSString *failure = nil;
        for (NSURL *u in urls) {
            @autoreleasepool {
                NSString *rawName = u.lastPathComponent;
                NSString *nm = FKSanitize(rawName.length ? rawName : (folder ? @"文件夹" : @"file"));
                @try {
                    NSString *dst = uniquePath(pickedDir, nm);
                    if (folder) {
                        copyTree(u, dst, fm);
                    } else {
                        NSError *e = nil;
                        if (![fm copyItemAtURL:u toURL:[NSURL fileURLWithPath:dst] error:&e]) {
                            failure = [NSString stringWithFormat:@"无法读取：%@", rawName ?: nm];
                            break;
                        }
                    }
                    NSString *srcKey = u.path.length ? u.path : (u.absoluteString ?: nm);
                    [added addObject:@{@"path": dst, @"name": dst.lastPathComponent ?: nm, @"src": srcKey, @"isTree": @(folder)}];
                } @catch (NSException *ex) {
                    failure = ex.reason ?: @"复制失败";
                    break;
                }
            }
        }
        for (NSURL *u in scoped) [u stopAccessingSecurityScopedResource];
        dispatch_async(dispatch_get_main_queue(), ^{
            for (NSDictionary *it in added) if (![ws pickedHasSrc:it[@"src"]]) [ws.picked addObject:it];
            [ws setBusy:NO];
            ws.tvCompressStatus.textColor = C_MUTED;
            ws.tvCompressStatus.text = @"选择文件/文件夹，选好格式和方式后点「开始压缩」";
            [ws refreshPicked];
            if (failure) [ws showErrorAlert:@"添加失败" message:failure];
        });
    });
}

// ======================= busy / alerts =======================

- (void)setBusy:(BOOL)b {
    _busy = b;
    self.menuBtn.enabled = !b;
    self.menuBtn.alpha = b ? 0.4 : 1.0;
    styleChipsEnabled(self.fmtChips, !b);
    [self refreshStratChipsEnabled];
    self.btnSort.enabled = !b;
    self.btnCompress.enabled = !b;
    self.btnCompress.alpha = b ? 0.45 : 1.0;
    self.btnFiles.enabled = !b;
    self.btnFolder.enabled = !b;
    self.btnClear.enabled = !b;
    self.pwField.enabled = !b && self.fmtIdx == 0;
    self.btnOpenArc.enabled = !b;
    self.btnOpenArc.alpha = b ? 0.45 : 1.0;
    BOOL canExtract = !b && self.arcPath != nil;
    self.btnExtract.enabled = canExtract;
    self.btnExtract.alpha = canExtract ? 1.0 : 0.45;
    self.btnTest.enabled = canExtract;
    self.btnTest.alpha = canExtract ? 1.0 : 0.45;
    self.btnCancel.hidden = !(b && self.cancelableWork);
    self.searchField.enabled = !b;
    self.entriesTable.userInteractionEnabled = !b;
}

- (void)toast:(NSString *)msg {
    if (msg.length == 0) return;
    UILabel *l = [UILabel new];
    l.text = [NSString stringWithFormat:@"\n  %@  \n", msg];
    l.textColor = UIColor.whiteColor;
    l.font = [UIFont systemFontOfSize:13];
    l.textAlignment = NSTextAlignmentCenter;
    l.numberOfLines = 0;
    l.backgroundColor = [UIColor colorWithWhite:0.0 alpha:0.82];
    l.layer.cornerRadius = 10;
    l.layer.masksToBounds = YES;
    l.translatesAutoresizingMaskIntoConstraints = NO;
    [self.view addSubview:l];
    [NSLayoutConstraint activateConstraints:@[
        [l.centerXAnchor constraintEqualToAnchor:self.view.centerXAnchor],
        [l.bottomAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.bottomAnchor constant:-72],
        [l.leadingAnchor constraintGreaterThanOrEqualToAnchor:self.view.leadingAnchor constant:30],
        [l.trailingAnchor constraintLessThanOrEqualToAnchor:self.view.trailingAnchor constant:-30],
    ]];
    l.alpha = 0;
    [UIView animateWithDuration:0.15 animations:^{ l.alpha = 1; } completion:^(BOOL f) {
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(1.6 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
            [UIView animateWithDuration:0.3 animations:^{ l.alpha = 0; } completion:^(BOOL f2) { [l removeFromSuperview]; }];
        });
    }];
}

- (void)showAlert:(NSString *)title message:(NSString *)msg {
    UIAlertController *ac = [UIAlertController alertControllerWithTitle:title message:msg preferredStyle:UIAlertControllerStyleAlert];
    [ac addAction:[UIAlertAction actionWithTitle:@"确定" style:UIAlertActionStyleDefault handler:nil]];
    [self presentModal:ac retries:60 failure:nil];
}

- (void)showErrorAlert:(NSString *)title message:(NSString *)msg {
    // Every error dialog goes through the Chinese mapping (unknown text is shown unchanged).
    NSString *shown = FKFriendlyError(msg ?: @"未知错误");
    UIAlertController *ac = [UIAlertController alertControllerWithTitle:title message:shown preferredStyle:UIAlertControllerStyleAlert];
    [ac addAction:[UIAlertAction actionWithTitle:@"确定" style:UIAlertActionStyleDefault handler:nil]];
    [self presentModal:ac retries:60 failure:nil];
}

- (void)askPassword:(NSString *)hint onOk:(void (^)(NSString *pw))onOk {
    UIAlertController *ac = [UIAlertController alertControllerWithTitle:@"需要密码" message:hint preferredStyle:UIAlertControllerStyleAlert];
    [ac addTextFieldWithConfigurationHandler:^(UITextField *tf) {
        tf.placeholder = @"密码";
        tf.secureTextEntry = YES;
        tf.autocapitalizationType = UITextAutocapitalizationTypeNone;
        tf.autocorrectionType = UITextAutocorrectionTypeNo;
    }];
    __weak typeof(self) ws = self;
    [ac addAction:[UIAlertAction actionWithTitle:@"取消" style:UIAlertActionStyleCancel handler:^(UIAlertAction *a) {
        ws.tvBrowseStatus.textColor = C_MUTED;
        ws.tvBrowseStatus.text = @"已取消输入密码";
        [ws setBusy:NO];
    }]];
    [ac addAction:[UIAlertAction actionWithTitle:@"确定" style:UIAlertActionStyleDefault handler:^(UIAlertAction *a) {
        NSString *pw = ac.textFields.firstObject.text ?: @"";
        if (pw.length == 0) {
            ws.tvBrowseStatus.textColor = C_MUTED;
            ws.tvBrowseStatus.text = @"未输入密码";
            [ws toast:@"密码不能为空"];
            [ws setBusy:NO];
            return;
        }
        onOk(pw);
    }]];
    __weak typeof(self) ws2 = self;
    [self presentModal:ac retries:40 failure:^{
        [ws2 resetArchiveState:@"没能弹出密码输入框，请重试"];
    }];
}

// ======================= browse page =======================

- (void)buildBrowsePage {
    self.pageBrowse = [UIView new];
    self.pageBrowse.backgroundColor = C_BG;
    self.pageBrowse.translatesAutoresizingMaskIntoConstraints = NO;
    [self.view addSubview:self.pageBrowse];
    [NSLayoutConstraint activateConstraints:@[
        [self.pageBrowse.topAnchor constraintEqualToAnchor:self.tabBar.bottomAnchor],
        [self.pageBrowse.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
        [self.pageBrowse.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
        [self.pageBrowse.bottomAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.bottomAnchor],
    ]];

    UIStackView *bstack = [UIStackView new];
    bstack.axis = UILayoutConstraintAxisVertical;
    bstack.spacing = 10;
    bstack.alignment = UIStackViewAlignmentFill;
    bstack.layoutMargins = UIEdgeInsetsMake(12, 12, 8, 12);
    bstack.layoutMarginsRelativeArrangement = YES;
    bstack.translatesAutoresizingMaskIntoConstraints = NO;
    [self.pageBrowse addSubview:bstack];
    [NSLayoutConstraint activateConstraints:@[
        [bstack.topAnchor constraintEqualToAnchor:self.pageBrowse.topAnchor],
        [bstack.leadingAnchor constraintEqualToAnchor:self.pageBrowse.leadingAnchor],
        [bstack.trailingAnchor constraintEqualToAnchor:self.pageBrowse.trailingAnchor],
        [bstack.bottomAnchor constraintEqualToAnchor:self.pageBrowse.bottomAnchor],
    ]];

    // ---- top card: open + search/sort ----
    UIStackView *c1 = mkCard();
    UIStackView *row = mkRow(10);
    self.btnOpenArc = mkSmallBtn(@"打开压缩包");
    self.btnOpenArc.titleLabel.font = [UIFont boldSystemFontOfSize:13];
    [self.btnOpenArc setTitleColor:UIColor.whiteColor forState:UIControlStateNormal];
    self.btnOpenArc.backgroundColor = C_BLUE;
    self.btnOpenArc.layer.borderWidth = 0;
    [self.btnOpenArc addTarget:self action:@selector(pickArchive) forControlEvents:UIControlEventTouchUpInside];
    [row addArrangedSubview:self.btnOpenArc];
    self.tvArcInfo = mkLabel(@"支持 .fuck / .zip / .tar / .tar.gz", 12.5, C_MUTED, NO);
    [self.tvArcInfo setContentHuggingPriority:1 forAxis:UILayoutConstraintAxisHorizontal];
    [self.tvArcInfo setContentCompressionResistancePriority:1 forAxis:UILayoutConstraintAxisHorizontal];
    [row addArrangedSubview:self.tvArcInfo];
    [c1 addArrangedSubview:row];

    UIStackView *tools = mkRow(6);
    self.searchField = [UITextField new];
    styleField(self.searchField);
    self.searchField.font = [UIFont systemFontOfSize:13];
    self.searchField.placeholder = @"搜索条目（名称/路径）";
    self.searchField.returnKeyType = UIReturnKeyDone;
    self.searchField.delegate = self;
    self.searchField.clearButtonMode = UITextFieldViewModeWhileEditing;
    [self.searchField setContentHuggingPriority:1 forAxis:UILayoutConstraintAxisHorizontal];
    [tools addArrangedSubview:self.searchField];
    [self.searchField.heightAnchor constraintEqualToConstant:36].active = YES;
    self.btnSort = mkSmallBtn(@"排序：名称");
    [self.btnSort addTarget:self action:@selector(onSortClicked) forControlEvents:UIControlEventTouchUpInside];
    [tools addArrangedSubview:self.btnSort];
    [c1 addArrangedSubview:tools];
    [bstack addArrangedSubview:c1];

    // ---- recents (shown only while no archive is open) ----
    self.recentStack = [UIStackView new];
    self.recentStack.axis = UILayoutConstraintAxisVertical;
    self.recentStack.spacing = 0;
    self.recentStack.hidden = YES;
    self.recentStack.translatesAutoresizingMaskIntoConstraints = NO;
    [bstack addArrangedSubview:self.recentStack];

    // ---- entry list ----
    UIView *listCard = [UIView new];
    listCard.backgroundColor = C_PANEL;
    listCard.layer.cornerRadius = 10;
    listCard.layer.borderWidth = 1;
    listCard.layer.borderColor = C_LINE.CGColor;
    listCard.translatesAutoresizingMaskIntoConstraints = NO;
    [listCard setContentHuggingPriority:1 forAxis:UILayoutConstraintAxisVertical];
    [listCard setContentCompressionResistancePriority:1 forAxis:UILayoutConstraintAxisVertical];
    self.entriesTable = [[UITableView alloc] initWithFrame:CGRectZero style:UITableViewStylePlain];
    self.entriesTable.translatesAutoresizingMaskIntoConstraints = NO;
    self.entriesTable.dataSource = self;
    self.entriesTable.delegate = self;
    self.entriesTable.rowHeight = UITableViewAutomaticDimension;
    self.entriesTable.estimatedRowHeight = 56;
    self.entriesTable.separatorStyle = UITableViewCellSeparatorStyleNone;
    self.entriesTable.backgroundColor = UIColor.clearColor;
    self.entriesTable.keyboardDismissMode = UIScrollViewKeyboardDismissModeOnDrag;
    [self.entriesTable registerClass:[FKEntryCell class] forCellReuseIdentifier:@"entry"];
    [listCard addSubview:self.entriesTable];
    [NSLayoutConstraint activateConstraints:@[
        [self.entriesTable.topAnchor constraintEqualToAnchor:listCard.topAnchor constant:4],
        [self.entriesTable.leadingAnchor constraintEqualToAnchor:listCard.leadingAnchor],
        [self.entriesTable.trailingAnchor constraintEqualToAnchor:listCard.trailingAnchor],
        [self.entriesTable.bottomAnchor constraintEqualToAnchor:listCard.bottomAnchor constant:-4],
    ]];
    NSLayoutConstraint *minH = [listCard.heightAnchor constraintGreaterThanOrEqualToConstant:110];
    minH.priority = 999;
    minH.active = YES;
    [bstack addArrangedSubview:listCard];
    UILongPressGestureRecognizer *lp = [[UILongPressGestureRecognizer alloc] initWithTarget:self action:@selector(onLongPress:)];
    [self.entriesTable addGestureRecognizer:lp];

    // ---- bottom action card ----
    UIStackView *c2 = mkCard();
    self.btnExtract = mkBigBtn(@"解压全部到…");
    [self.btnExtract addTarget:self action:@selector(onExtractClicked) forControlEvents:UIControlEventTouchUpInside];
    [c2 addArrangedSubview:self.btnExtract];
    UIStackView *act = mkRow(8);
    self.btnTest = mkSmallBtn(@"测试归档（校验完整性）");
    [self.btnTest addTarget:self action:@selector(onTestClicked) forControlEvents:UIControlEventTouchUpInside];
    [act addArrangedSubview:self.btnTest];
    self.btnCancel = mkSmallBtn(@"取消");
    [self.btnCancel setTitleColor:C_RED forState:UIControlStateNormal];
    self.btnCancel.hidden = YES;
    [self.btnCancel addTarget:self action:@selector(onCancelClicked) forControlEvents:UIControlEventTouchUpInside];
    [act addArrangedSubview:self.btnCancel];
    [c2 addArrangedSubview:act];

    self.pbBrowse = [[UIProgressView alloc] initWithProgressViewStyle:UIProgressViewStyleDefault];
    self.pbBrowse.translatesAutoresizingMaskIntoConstraints = NO;
    self.pbBrowse.progressTintColor = C_BLUE;
    self.pbBrowse.trackTintColor = C_LINE;
    self.pbBrowse.hidden = YES;
    self.pbBrowse.progress = 0;
    [c2 addArrangedSubview:self.pbBrowse];
    [self.pbBrowse.heightAnchor constraintEqualToConstant:8].active = YES;

    self.tvBrowseStatus = mkLabel(@"打开压缩包后，点条目预览；或解压全部到所选文件夹", 12.5, C_MUTED, NO);
    [c2 addArrangedSubview:self.tvBrowseStatus];
    [bstack addArrangedSubview:c2];
}

- (void)refreshSortLabel {
    if (!self.btnSort) return;
    [self.btnSort setTitle:(self.sortMode == 0 ? @"排序：名称" : (self.sortMode == 1 ? @"排序：大小" : @"排序：类型"))
                  forState:UIControlStateNormal];
}

- (void)onSortClicked {
    if (self.busy) return;
    self.sortMode = (self.sortMode + 1) % 3;
    [self refreshSortLabel];
    [self rebuildBrowseList];
}

- (NSArray<NSDictionary *> *)sortEntries:(NSArray<NSDictionary *> *)list {
    NSInteger m = self.sortMode;
    return [list sortedArrayUsingComparator:^NSComparisonResult(NSDictionary *a, NSDictionary *b) {
        NSString *na = a[@"name"] ?: @"", *nb = b[@"name"] ?: @"";
        if (m == 1) {
            long long sa = [a[@"size"] longLongValue], sb = [b[@"size"] longLongValue];
            if (sa != sb) return sa > sb ? NSOrderedAscending : NSOrderedDescending;
        } else if (m == 2) {
            NSComparisonResult r = [entryExt(na) compare:entryExt(nb)];
            if (r != NSOrderedSame) return r;
        }
        return [na.lowercaseString compare:nb.lowercaseString];
    }];
}

- (void)browseUp {
    if (self.arcCwd.length == 0) return;
    NSString *trimmed = self.arcCwd;
    while ([trimmed hasSuffix:@"/"]) trimmed = [trimmed substringToIndex:trimmed.length - 1];
    NSRange sl = [trimmed rangeOfString:@"/" options:NSBackwardsSearch];
    self.arcCwd = sl.location == NSNotFound ? @"" : [trimmed substringToIndex:sl.location + 1];
    [self rebuildBrowseList];
}

- (void)rebuildBrowseList {
    [self.shown removeAllObjects];
    if (self.entries.count == 0) {
        if (!self.arcPath) {
            self.tvArcInfo.text = @"支持 .fuck / .zip / .tar / .tar.gz";
        } else {
            self.tvArcInfo.text = [NSString stringWithFormat:@"%@ · %@ · 0 条 · 位置 /%@",
                                   self.arcName ?: @"", self.arcFormat ?: @"",
                                   self.arcPw.length > 0 ? @" · 已加密" : @""];
            [self.shown addObject:@{@"path": @"", @"name": @"这个压缩包是空的（没有任何条目）", @"dir": @NO,
                                    @"size": @0, @"method": @"", @"isNote": @YES}];
        }
        [self refreshRecentUI];
        [self.entriesTable reloadData];
        return;
    }
    [self refreshRecentUI];
    NSString *trimmedQ = [self.searchQuery stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
    NSString *q = trimmedQ.lowercaseString;
    if (q.length > 0) {
        for (NSDictionary *e in self.entries) {
            NSString *p = e[@"path"] ?: @"";
            if ([p.lowercaseString rangeOfString:q].location != NSNotFound) [self.shown addObject:e];
        }
        NSArray *sorted = [self sortEntries:self.shown];
        [self.shown setArray:sorted];
        self.tvArcInfo.text = [NSString stringWithFormat:@"%@ · 搜索「%@」：%lu 条", self.arcName ?: @"", trimmedQ, (unsigned long)self.shown.count];
    } else {
        NSString *cwd = self.arcCwd ?: @"";
        NSMutableArray<NSDictionary *> *dirs = [NSMutableArray array];
        NSMutableSet<NSString *> *dirSet = [NSMutableSet set];
        NSMutableArray<NSDictionary *> *files = [NSMutableArray array];
        for (NSDictionary *e in self.entries) {
            NSString *path = e[@"path"] ?: @"";
            if (![path hasPrefix:cwd] || path.length <= cwd.length) continue;
            NSString *rest = [path substringFromIndex:cwd.length];
            NSString *method = e[@"method"] ?: @"";
            if ([rest hasSuffix:@"/"]) {
                NSString *nm = rest;
                while ([nm hasSuffix:@"/"]) nm = [nm substringToIndex:nm.length - 1];
                if (nm.length > 0 && [nm rangeOfString:@"/"].location == NSNotFound && ![dirSet containsObject:nm]) {
                    [dirSet addObject:nm];
                    [dirs addObject:@{@"path": [cwd stringByAppendingFormat:@"%@/", nm], @"name": nm, @"dir": @YES, @"size": @0, @"method": method}];
                }
            } else {
                NSRange sl = [rest rangeOfString:@"/"];
                if (sl.location != NSNotFound) {
                    NSString *d = [rest substringToIndex:sl.location];
                    if (d.length > 0 && ![dirSet containsObject:d]) {
                        [dirSet addObject:d];
                        [dirs addObject:@{@"path": [cwd stringByAppendingFormat:@"%@/", d], @"name": d, @"dir": @YES, @"size": @0, @"method": @""}];
                    }
                } else if ([e[@"dir"] boolValue]) {
                    if (![dirSet containsObject:rest]) {
                        [dirSet addObject:rest];
                        [dirs addObject:@{@"path": [cwd stringByAppendingFormat:@"%@/", rest], @"name": rest, @"dir": @YES, @"size": @0, @"method": method}];
                    }
                } else {
                    [files addObject:@{@"path": path, @"name": rest, @"dir": @NO, @"size": e[@"size"] ?: @0, @"method": method}];
                }
            }
        }
        if (cwd.length > 0) {
            [self.shown addObject:@{@"path": @"..", @"name": @"..（上一级）", @"dir": @YES, @"size": @0, @"method": @"", @"isUp": @YES}];
        }
        [self.shown addObjectsFromArray:[self sortEntries:dirs]];
        [self.shown addObjectsFromArray:[self sortEntries:files]];
        NSString *where = cwd.length > 0 ? [@"/" stringByAppendingString:[cwd substringToIndex:cwd.length - 1]] : @"/";
        self.tvArcInfo.text = [NSString stringWithFormat:@"%@ · %@ · %lu 条 · 位置 %@%@",
                               self.arcName ?: @"", self.arcFormat ?: @"", (unsigned long)self.entries.count, where,
                               self.arcPw.length > 0 ? @" · 已加密" : @""];
    }
    [self.entriesTable reloadData];
}

- (void)searchChanged:(NSNotification *)n {
    NSString *q = self.searchField.text ?: @"";
    if ([q isEqualToString:self.searchQuery]) return;
    self.searchQuery = q;
    if (self.entries.count > 0) [self rebuildBrowseList];
}

- (BOOL)textFieldShouldReturn:(UITextField *)textField {
    [textField resignFirstResponder];
    return YES;
}

// ---- table view ----

- (NSDictionary *)entryAtRow:(NSInteger)row {
    return (row >= 0 && row < (NSInteger)self.shown.count) ? self.shown[(NSUInteger)row] : nil;
}

- (NSInteger)tableView:(UITableView *)tableView numberOfRowsInSection:(NSInteger)section {
    return (NSInteger)self.shown.count;
}

- (UITableViewCell *)tableView:(UITableView *)tableView cellForRowAtIndexPath:(NSIndexPath *)indexPath {
    FKEntryCell *cell = [tableView dequeueReusableCellWithIdentifier:@"entry" forIndexPath:indexPath];
    NSDictionary *e = [self entryAtRow:indexPath.row];
    if (e) {
        NSString *trim = [self.searchQuery stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
        [cell configureWithEntry:e searching:(trim.length > 0)];
    }
    return cell;
}

- (void)tableView:(UITableView *)tableView didSelectRowAtIndexPath:(NSIndexPath *)indexPath {
    [tableView deselectRowAtIndexPath:indexPath animated:YES];
    NSDictionary *e = [self entryAtRow:indexPath.row];
    if (!e || self.busy) return;
    if ([e[@"isNote"] boolValue]) return;
    if ([e[@"isUp"] boolValue]) { [self browseUp]; return; }
    if ([e[@"dir"] boolValue]) {
        NSString *p = e[@"path"] ?: @"";
        if (![p hasSuffix:@"/"]) p = [p stringByAppendingString:@"/"];
        self.arcCwd = p;
        self.searchQuery = @"";
        self.searchField.text = @"";
        [self rebuildBrowseList];
        return;
    }
    [self previewEntry:e];
}

- (void)onLongPress:(UILongPressGestureRecognizer *)g {
    if (g.state != UIGestureRecognizerStateBegan || self.busy) return;
    CGPoint pt = [g locationInView:self.entriesTable];
    NSIndexPath *ip = [self.entriesTable indexPathForRowAtPoint:pt];
    if (!ip) return;
    NSDictionary *e = [self entryAtRow:ip.row];
    if (!e || [e[@"dir"] boolValue]) return;
    UIAlertController *ac = [UIAlertController alertControllerWithTitle:e[@"name"] message:nil preferredStyle:UIAlertControllerStyleActionSheet];
    __weak typeof(self) ws = self;
    [ac addAction:[UIAlertAction actionWithTitle:@"预览" style:UIAlertActionStyleDefault handler:^(UIAlertAction *a) { [ws previewEntry:e]; }]];
    [ac addAction:[UIAlertAction actionWithTitle:@"另存为…" style:UIAlertActionStyleDefault handler:^(UIAlertAction *a) { [ws saveEntryAs:e]; }]];
    [ac addAction:[UIAlertAction actionWithTitle:@"取消" style:UIAlertActionStyleCancel handler:nil]];
    UITableViewCell *cell = [self.entriesTable cellForRowAtIndexPath:ip];
    ac.popoverPresentationController.sourceView = cell ?: self.entriesTable;
    ac.popoverPresentationController.sourceRect = cell ? cell.bounds : self.entriesTable.bounds;
    [self presentModal:ac retries:40 failure:nil];
}

// ======================= open archive =======================

- (void)pickArchive {
    if (self.busy) return;
    UIDocumentPickerViewController *p = [[UIDocumentPickerViewController alloc] initForOpeningContentTypes:@[UTTypeData] asCopy:NO];
    p.allowsMultipleSelection = NO;
    p.delegate = self;
    self.pickerMode = PICK_ARCHIVE;
    [self presentModal:p retries:40 failure:^{ [self toast:@"无法打开文件选择器，请重试"]; }];
}

/// Drop the session + list without touching busy/progress state.
- (void)clearArchiveState {
    [self.entries removeAllObjects];
    self.arcPath = nil;
    self.arcName = @"";
    self.arcPw = @"";
    self.arcFormat = @"";
    self.arcCwd = @"";
    self.searchQuery = @"";
    self.searchField.text = @"";
    FKClose();
    [self rebuildBrowseList];
}

- (void)resetArchiveState:(NSString *)statusText {
    [self clearArchiveState];
    [self endLongTask];
    self.pbBrowse.hidden = YES;
    self.cancelableWork = NO;
    self.tvBrowseStatus.textColor = C_MUTED;
    self.tvBrowseStatus.text = statusText;
    [self setBusy:NO];
}

- (void)openArchiveURL:(NSURL *)url {
    if (self.busy) { [self toast:@"有任务正在进行中，请稍候…"]; return; }
    [self clearArchiveState];
    [self setBusy:YES];
    self.pbBrowse.hidden = NO;
    self.pbBrowse.progress = 0;
    self.tvBrowseStatus.textColor = C_MUTED;
    self.tvBrowseStatus.text = @"正在读取压缩包…";
    NSString *rawName = url.lastPathComponent.length ? url.lastPathComponent : @"archive";
    NSString *name = FKSanitize(rawName);
    NSString *dir = [[self cacheDir] stringByAppendingPathComponent:@"arc"];
    __weak typeof(self) ws = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        NSFileManager *fm = [NSFileManager defaultManager];
        [fm removeItemAtPath:dir error:NULL];
        [fm createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:NULL];
        NSString *dst = [dir stringByAppendingPathComponent:name];
        BOOL scoped = [url startAccessingSecurityScopedResource];
        NSData *bm = nil;
        if (ws.wantBookmark && scoped) {
            bm = [url bookmarkDataWithOptions:0 includingResourceValuesForKeys:nil relativeToURL:nil error:NULL];
        }
        NSError *ce = nil;
        BOOL ok = [fm copyItemAtURL:url toURL:[NSURL fileURLWithPath:dst] error:&ce];
        if (scoped) [url stopAccessingSecurityScopedResource];
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!ok) {
                ws.wantBookmark = NO;
                [ws resetArchiveState:[@"打开失败：" stringByAppendingString:FKFriendlyError(ce.localizedDescription ?: @"无法读取文件")]];
                [ws showErrorAlert:@"打开失败" message:ce.localizedDescription ?: @"无法读取文件"];
                return;
            }
            if (ws.wantBookmark) {
                ws.pendingRecentBookmark = bm;
                ws.wantBookmark = NO;
            }
            ws.arcName = name;
            [ws tryOpenPath:dst password:@""];
        });
    });
}

- (BOOL)isPasswordError:(NSString *)msg {
    NSString *l = msg.lowercaseString;
    // KDF parameter errors ("fuck: kdf memory parameter out of range") mean a corrupt or
    // unsupported header, NOT a missing password — treating them as password errors made the
    // password prompt loop forever.
    if ([l rangeOfString:@"kdf"].location != NSNotFound) return NO;
    return [l rangeOfString:@"password required"].location != NSNotFound ||
           [l rangeOfString:@"wrong password"].location != NSNotFound ||
           [l rangeOfString:@"decrypt failed"].location != NSNotFound ||
           [l rangeOfString:@"密码"].location != NSNotFound;
}

- (void)tryOpenPath:(NSString *)f password:(NSString *)pw {
    __weak typeof(self) ws = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        NSError *err = nil;
        NSDictionary *j = FKOpen(f, pw ?: @"", &err);
        if (j) {
            dispatch_async(dispatch_get_main_queue(), ^{ [ws onOpenedJSON:j path:f password:pw ?: @""]; });
            return;
        }
        NSString *msg = err.localizedDescription ?: @"打不开这个压缩包";
        if ([ws isPasswordError:msg]) {
            NSString *l = msg.lowercaseString;
            NSString *hint;
            if ([l rangeOfString:@"decrypt failed"].location != NSNotFound) hint = @"密码错误，或压缩包已损坏（请重试，或换一个完好的文件）";
            else if ([l rangeOfString:@"wrong"].location != NSNotFound) hint = @"密码错误，请重试";
            else hint = @"这个压缩包已加密，请输入密码";
            dispatch_async(dispatch_get_main_queue(), ^{
                ws.pbBrowse.hidden = YES;
                [ws askPassword:hint onOk:^(NSString *p) {
                    ws.pbBrowse.hidden = NO;
                    ws.pbBrowse.progress = 0;
                    ws.tvBrowseStatus.textColor = C_MUTED;
                    ws.tvBrowseStatus.text = @"正在解锁…";
                    [ws tryOpenPath:f password:p];
                }];
            });
        } else {
            dispatch_async(dispatch_get_main_queue(), ^{
                [ws resetArchiveState:[@"打不开：" stringByAppendingString:FKFriendlyError(msg)]];
                [ws showErrorAlert:@"打不开这个压缩包" message:msg];
            });
        }
    });
}

- (void)onOpenedJSON:(NSDictionary *)j path:(NSString *)f password:(NSString *)pw {
    NSArray *items = [j[@"items"] isKindOfClass:[NSArray class]] ? j[@"items"] : @[];
    NSMutableArray<NSDictionary *> *list = [NSMutableArray array];
    for (id it in items) {
        if (![it isKindOfClass:[NSDictionary class]]) continue;
        NSString *rawPath = [it[@"path"] isKindOfClass:[NSString class]] ? it[@"path"] : @"";
        // Display path is normalised the same way extraction normalises it: backslashes become
        // slashes and a leading "./" (common in tar files made with `tar czf x .`) is dropped.
        NSString *path = [rawPath stringByReplacingOccurrencesOfString:@"\\" withString:@"/"];
        while ([path hasPrefix:@"./"]) path = [path substringFromIndex:2];
        NSString *nm = path;
        while ([nm hasSuffix:@"/"]) nm = [nm substringToIndex:nm.length - 1];
        NSRange sl = [nm rangeOfString:@"/" options:NSBackwardsSearch];
        if (sl.location != NSNotFound) nm = [nm substringFromIndex:sl.location + 1];
        if (nm.length == 0) nm = path.length ? path : rawPath;
        [list addObject:@{
            @"path": path,
            @"raw": rawPath,
            @"name": nm,
            @"dir": @([it[@"dir"] boolValue]),
            @"size": @([it[@"size"] longLongValue]),
            @"method": [it[@"method"] isKindOfClass:[NSString class]] ? it[@"method"] : @"",
        }];
    }
    [self.entries setArray:list];
    self.wantBookmark = NO;
    self.arcPath = f;
    self.arcPw = pw;
    self.arcFormat = [j[@"format"] isKindOfClass:[NSString class]] ? j[@"format"] : @"";
    self.arcCwd = @"";
    self.searchQuery = @"";
    self.searchField.text = @"";
    if (!self.recentRemembered && self.pendingRecentBookmark) {
        [self rememberRecentName:self.arcName bookmark:self.pendingRecentBookmark];
        self.recentRemembered = YES;
    }
    [self rebuildBrowseList];
    self.pbBrowse.hidden = YES;
    [self setBusy:NO];
    self.tvBrowseStatus.textColor = C_MUTED;
    self.tvBrowseStatus.text = @"点文件夹进入、点文件预览；长按可另存为；或点下方「解压全部到…」";
}

// ======================= recents =======================

- (NSArray<NSDictionary *> *)recentList {
    NSArray *a = [[NSUserDefaults standardUserDefaults] arrayForKey:@"fk_recent"];
    return [a isKindOfClass:[NSArray class]] ? a : @[];
}

- (void)rememberRecentName:(NSString *)name bookmark:(NSData *)bm {
    if (bm.length == 0) return;
    NSMutableArray *list = [NSMutableArray array];
    for (id o in [self recentList]) {
        if (![o isKindOfClass:[NSDictionary class]]) continue;
        NSData *ob = o[@"bm"];
        if ([ob isKindOfClass:[NSData class]] && [ob isEqualToData:bm]) continue;
        [list addObject:o];
    }
    [list insertObject:@{@"name": name.length ? name : @"archive", @"bm": bm} atIndex:0];
    while (list.count > 8) [list removeLastObject];
    [[NSUserDefaults standardUserDefaults] setObject:list forKey:@"fk_recent"];
}

- (void)clearRecent {
    [[NSUserDefaults standardUserDefaults] removeObjectForKey:@"fk_recent"];
    [self refreshRecentUI];
}

- (void)refreshRecentUI {
    if (!self.recentStack) return;
    for (UIView *v in [self.recentStack.arrangedSubviews copy]) {
        [self.recentStack removeArrangedSubview:v];
        [v removeFromSuperview];
    }
    if (self.arcPath != nil) { self.recentStack.hidden = YES; return; }
    NSArray<NSDictionary *> *recent = [self recentList];
    if (recent.count == 0) { self.recentStack.hidden = YES; return; }
    self.recentStack.hidden = NO;

    UIStackView *cardV = mkCard();
    UIStackView *head = mkRow(8);
    UILabel *t = mkLabel(@"最近打开", 13, C_MUTED, YES);
    [t setContentHuggingPriority:1 forAxis:UILayoutConstraintAxisHorizontal];
    [t setContentCompressionResistancePriority:1 forAxis:UILayoutConstraintAxisHorizontal];
    [head addArrangedSubview:t];
    UIButton *clr = [UIButton buttonWithType:UIButtonTypeCustom];
    [clr setTitle:@"清除" forState:UIControlStateNormal];
    [clr setTitleColor:C_BLUE forState:UIControlStateNormal];
    clr.titleLabel.font = [UIFont systemFontOfSize:12];
    clr.contentEdgeInsets = UIEdgeInsetsMake(4, 8, 4, 0);
    [clr addTarget:self action:@selector(clearRecent) forControlEvents:UIControlEventTouchUpInside];
    [head addArrangedSubview:clr];
    [cardV addArrangedSubview:head];

    NSUInteger lim = MIN(recent.count, (NSUInteger)5);
    for (NSUInteger i = 0; i < lim; i++) {
        NSDictionary *o = recent[i];
        NSString *nm = [o[@"name"] isKindOfClass:[NSString class]] ? o[@"name"] : @"archive";
        UIButton *b = [UIButton buttonWithType:UIButtonTypeCustom];
        [b setTitle:[@"▸ " stringByAppendingString:nm] forState:UIControlStateNormal];
        [b setTitleColor:C_FG forState:UIControlStateNormal];
        b.titleLabel.font = [UIFont systemFontOfSize:13.5];
        b.contentHorizontalAlignment = UIControlContentHorizontalAlignmentLeft;
        b.titleLabel.lineBreakMode = NSLineBreakByTruncatingMiddle;
        b.contentEdgeInsets = UIEdgeInsetsMake(8, 0, 8, 0);
        b.tag = (NSInteger)i;
        [b addTarget:self action:@selector(recentTapped:) forControlEvents:UIControlEventTouchUpInside];
        [cardV addArrangedSubview:b];
    }
    [self.recentStack addArrangedSubview:cardV];
}

- (void)recentTapped:(UIButton *)b {
    if (self.busy) { [self toast:@"有任务正在进行中，请稍候…"]; return; }
    NSArray<NSDictionary *> *recent = [self recentList];
    if (b.tag < 0 || b.tag >= (NSInteger)recent.count) return;
    NSDictionary *o = recent[(NSUInteger)b.tag];
    NSData *bm = o[@"bm"];
    if (![bm isKindOfClass:[NSData class]]) { [self toast:@"找不到这个压缩包"]; return; }
    BOOL stale = NO;
    NSError *e = nil;
    NSURL *u = [NSURL URLByResolvingBookmarkData:bm options:NSURLBookmarkResolutionWithoutUI relativeToURL:nil bookmarkDataIsStale:&stale error:&e];
    if (!u) {
        [self toast:@"找不到这个压缩包（可能已被移走或删除）"];
        return;
    }
    self.pendingRecentBookmark = bm;
    self.recentRemembered = NO;
    self.wantBookmark = NO;
    [self openArchiveURL:u];
}

// ======================= preview =======================

- (void)previewEntry:(NSDictionary *)e {
    if (self.busy) return;
    self.cancelableWork = YES;
    self.cancelRequested = NO;
    FKResetCancel();
    [self beginLongTask];
    [self setBusy:YES];
    self.pbBrowse.hidden = NO;
    self.pbBrowse.progress = 0;
    self.tvBrowseStatus.textColor = C_MUTED;
    self.tvBrowseStatus.text = [NSString stringWithFormat:@"正在解码 %@ …", e[@"name"]];
    NSString *path = e[@"raw"] ?: e[@"path"];
    long long size = [e[@"size"] longLongValue];
    __weak typeof(self) ws = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        NSError *err = nil;
        NSData *head = FKPreview(path, 4096, &err);
        if (!head) {
            NSString *m = err.localizedDescription ?: @"没有读到内容";
            dispatch_async(dispatch_get_main_queue(), ^{
                [ws finishPreviewBusy];
                ws.tvBrowseStatus.textColor = C_RED;
                ws.tvBrowseStatus.text = [@"预览失败：" stringByAppendingString:FKFriendlyError(m)];
                [ws showErrorAlert:@"预览失败" message:m];
            });
            return;
        }
        BOOL img = FKLooksLikeImage(head);
        int64_t cap = img ? (int64_t)MIN(size, 32LL * 1024 * 1024) : (int64_t)(256 * 1024);
        NSData *bytes = head;
        if (size > 4096) {
            FKProgressCancelBlock pb = ^BOOL(uint64_t done, uint64_t total) {
                if (ws.cancelRequested) return NO;
                int pct = total > 0 ? (int)((double)done * 100.0 / (double)total) : 0;
                if (pct > 100) pct = 100;
                float prog = total > 0 ? (float)((double)done / (double)total) : 0;
                dispatch_async(dispatch_get_main_queue(), ^{
                    if (!ws.busy) return;
                    ws.pbBrowse.progress = prog;
                    if ([ws.tvBrowseStatus.text hasPrefix:@"正在取消"]) return;
                    ws.tvBrowseStatus.text = [NSString stringWithFormat:@"正在解码 %@ … %d%%", e[@"name"], pct];
                });
                return YES;
            };
            NSError *e2 = nil;
            NSData *more = FKPreviewCb(path, cap, pb, &e2);
            if (more) {
                bytes = more;
            } else if (e2 && [[e2.localizedDescription lowercaseString] rangeOfString:@"cancel"].location != NSNotFound) {
                dispatch_async(dispatch_get_main_queue(), ^{
                    [ws finishPreviewBusy];
                    ws.tvBrowseStatus.textColor = C_MUTED;
                    ws.tvBrowseStatus.text = @"已取消预览";
                });
                return;
            }
        }
        BOOL truncated = (long long)bytes.length < size;
        if (img && !truncated) {
            NSString *ierr = nil;
            long long ow = 0, oh = 0;
            UIImage *im = FKDecodeImage(bytes, &ierr, &ow, &oh);
            if (im) {
                dispatch_async(dispatch_get_main_queue(), ^{
                    [ws finishPreviewBusy];
                    [ws showImagePreview:e image:im origW:ow origH:oh];
                });
                return;
            }
            // too many pixels / undecodable: degrade to a hex preview with an explanatory note
            NSUInteger dumped = MIN(bytes.length, (NSUInteger)1024);
            NSString *txt = FKHexDump(bytes, 1024);
            NSString *note = [NSString stringWithFormat:@"%@（原图 %lld×%lld，%@）；十六进制预览前 %@",
                              ierr ?: @"图片无法解码", ow, oh, FKHuman((uint64_t)size), FKHuman((uint64_t)dumped)];
            dispatch_async(dispatch_get_main_queue(), ^{
                [ws finishPreviewBusy];
                [ws showTextPreview:e text:txt mono:YES note:note];
            });
            return;
        }
        NSString *txt;
        BOOL mono;
        NSString *note = nil;
        BOOL hasBom = (bytes.length >= 2 && (((const uint8_t *)bytes.bytes)[0] == 0xFF && ((const uint8_t *)bytes.bytes)[1] == 0xFE)) ||
                      (bytes.length >= 2 && (((const uint8_t *)bytes.bytes)[0] == 0xFE && ((const uint8_t *)bytes.bytes)[1] == 0xFF)) ||
                      (bytes.length >= 3 && (((const uint8_t *)bytes.bytes)[0] == 0xEF && ((const uint8_t *)bytes.bytes)[1] == 0xBB && ((const uint8_t *)bytes.bytes)[2] == 0xBF));
        if (img) {
            NSUInteger dumped = MIN(bytes.length, (NSUInteger)1024);
            txt = FKHexDump(bytes, 1024);
            mono = YES;
            note = [NSString stringWithFormat:@"图片 %@（%@）未按图片显示；十六进制预览前 %@", e[@"name"], FKHuman((uint64_t)size), FKHuman((uint64_t)dumped)];
        } else if (!hasBom && FKIsLikelyBinary(bytes)) {
            txt = FKHexDump(bytes, 4096);
            mono = YES;
            if (size > 4096) note = [NSString stringWithFormat:@"二进制预览：前 4.0 KB / 共 %@", FKHuman((uint64_t)size)];
        } else {
            txt = FKWrapLongLines(FKDecodeText(bytes), 1024);
            mono = NO;
            if (truncated) note = [NSString stringWithFormat:@"仅显示前 %@ / 共 %@", FKHuman((uint64_t)bytes.length), FKHuman((uint64_t)size)];
        }
        dispatch_async(dispatch_get_main_queue(), ^{
            [ws finishPreviewBusy];
            [ws showTextPreview:e text:txt mono:mono note:note];
        });
    });
}

- (void)finishPreviewBusy {
    self.cancelableWork = NO;
    self.pbBrowse.hidden = YES;
    [self endLongTask];
    [self setBusy:NO];
    if ([self.tvBrowseStatus.text hasPrefix:@"正在解码"]) {
        self.tvBrowseStatus.text = @"点条目预览，或点下方「解压全部到…」";
    }
}

- (void)showTextPreview:(NSDictionary *)e text:(NSString *)txt mono:(BOOL)mono note:(NSString *)note {
    NSString *body = [NSString stringWithFormat:@"%@%@", note.length ? [NSString stringWithFormat:@"【%@】\n\n", note] : @"", txt.length ? txt : @"（空文件）"];
    FKTextPreviewVC *vc = [FKTextPreviewVC new];
    vc.title = [NSString stringWithFormat:@"%@  (%@)", e[@"name"], FKHuman([e[@"size"] unsignedLongLongValue])];
    vc.bodyText = body;
    vc.mono = mono;
    __weak typeof(self) ws = self;
    vc.onSave = ^{ [ws saveEntryAs:e]; };
    UINavigationController *nav = [[UINavigationController alloc] initWithRootViewController:vc];
    [self presentModal:nav retries:40 failure:^{ [ws toast:@"预览窗口没能打开，请重试"]; }];
}

- (void)showImagePreview:(NSDictionary *)e image:(UIImage *)image origW:(long long)ow origH:(long long)oh {
    FKImagePreviewVC *vc = [FKImagePreviewVC new];
    vc.title = e[@"name"];
    vc.image = image;
    long long sw = ow > 0 ? ow : (long long)image.size.width;
    long long sh = oh > 0 ? oh : (long long)image.size.height;
    vc.subtitleText = [NSString stringWithFormat:@"原图 %lld × %lld  ·  %@", sw, sh, FKHuman([e[@"size"] unsignedLongLongValue])];
    __weak typeof(self) ws = self;
    vc.onSave = ^{ [ws saveEntryAs:e]; };
    UINavigationController *nav = [[UINavigationController alloc] initWithRootViewController:vc];
    [self presentModal:nav retries:40 failure:^{ [ws toast:@"预览窗口没能打开，请重试"]; }];
}

// ======================= extract / test =======================

- (void)onExtractClicked {
    if (self.busy) { [self toast:@"有任务正在进行中，请稍候…"]; return; }
    if (self.arcPath == nil) { [self toast:@"先打开压缩包"]; return; }
    UIDocumentPickerViewController *p = [[UIDocumentPickerViewController alloc] initForOpeningContentTypes:@[UTTypeFolder] asCopy:NO];
    p.allowsMultipleSelection = NO;
    p.delegate = self;
    self.pickerMode = PICK_EXTRACT_DIR;
    [self presentModal:p retries:40 failure:^{ [self toast:@"无法打开文件夹选择器，请重试"]; }];
}

- (void)onCancelClicked {
    if (!self.busy) return;
    self.cancelRequested = YES;
    FKCancelExtract();
    self.tvBrowseStatus.textColor = C_MUTED;
    self.tvBrowseStatus.text = @"正在取消…";
}

/// Shared progress block for FKExtract (extract + test).
- (FKProgressBlock)extractProgressBlock {
    __weak typeof(self) ws = self;
    return ^(uint64_t done, uint64_t total) {
        int pct = total > 0 ? (int)((double)done * 100.0 / (double)total) : 0;
        if (pct < 0) pct = 0;
        if (pct > 100) pct = 100;
        float prog = total > 0 ? (float)((double)done / (double)total) : 0;
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!ws.busy) return;
            ws.pbBrowse.progress = prog;
            if ([ws.tvBrowseStatus.text hasPrefix:@"正在取消"]) return;
            ws.tvBrowseStatus.text = [NSString stringWithFormat:@"正在解压… %d%%", pct];
        });
    };
}

/// What "测试归档" actually verifies depends on the container: .fuck stores CRC32 + SHA-256 per
/// file, zip stores CRC32 per file, tar.gz only has the gzip-level CRC32, plain tar has none.
- (NSString *)verifyMethodLabel {
    NSString *f = self.arcFormat.lowercaseString ?: @"";
    if ([f rangeOfString:@"fuck"].location != NSNotFound) return @"CRC32 + SHA-256";
    if ([f rangeOfString:@"zip"].location != NSNotFound) return @"CRC32";
    if ([f rangeOfString:@"gz"].location != NSNotFound) return @"gzip CRC32";
    return @"结构检查（tar 无校验和）";
}

- (void)onTestClicked {
    if (self.busy) return;
    if (self.arcPath == nil) { [self toast:@"先打开压缩包"]; return; }
    NSString *arc = self.arcPath;
    NSString *pw = self.arcPw ?: @"";
    self.cancelableWork = YES;
    self.cancelRequested = NO;
    FKResetCancel();
    [self beginLongTask];
    [self setBusy:YES];
    self.pbBrowse.hidden = NO;
    self.pbBrowse.progress = 0;
    self.tvBrowseStatus.textColor = C_MUTED;
    self.tvBrowseStatus.text = @"正在测试（解压到缓存并校验完整性）…";
    uint64_t ts = (uint64_t)([[NSDate date] timeIntervalSince1970] * 1000.0);
    NSString *outDir = [[self cacheDir] stringByAppendingPathComponent:[NSString stringWithFormat:@"test_%llu", ts]];
    FKProgressBlock prog = [self extractProgressBlock];
    __weak typeof(self) ws = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        NSError *err = nil;
        int64_t n = FKExtract(arc, outDir, pw, prog, &err);
        [[NSFileManager defaultManager] removeItemAtPath:outDir error:NULL];
        NSString *rawErr = err.localizedDescription ?: @"";
        dispatch_async(dispatch_get_main_queue(), ^{
            ws.pbBrowse.hidden = YES;
            ws.cancelableWork = NO;
            [ws endLongTask];
            [ws setBusy:NO];
            if (n >= 0 && !ws.cancelRequested) {
                NSString *label = [ws verifyMethodLabel];
                BOOL structOnly = [label hasPrefix:@"结构检查"];
                ws.tvBrowseStatus.textColor = C_GREEN;
                if (structOnly) {
                    ws.tvBrowseStatus.text = [NSString stringWithFormat:@"测试通过：%lld 个文件（仅结构检查；tar 无校验和）", n];
                    [ws showAlert:@"测试通过" message:[NSString stringWithFormat:@"已解出 %lld 个文件且结构完整。\n注意：tar 格式没有内置校验和，无法发现内容位翻转。", n]];
                } else {
                    ws.tvBrowseStatus.text = [NSString stringWithFormat:@"测试通过：%lld 个文件（%@ 校验一致）", n, label];
                    [ws showAlert:@"测试通过" message:[NSString stringWithFormat:@"全部 %lld 个文件校验一致（%@）。", n, label]];
                }
            } else if (n == -1 || ws.cancelRequested) {
                ws.tvBrowseStatus.textColor = C_MUTED;
                ws.tvBrowseStatus.text = @"已取消测试";
            } else {
                ws.tvBrowseStatus.textColor = C_RED;
                ws.tvBrowseStatus.text = [@"测试失败：" stringByAppendingString:FKFriendlyError(rawErr.length ? rawErr : @"未知错误")];
                [ws showErrorAlert:@"测试失败（压缩包可能已损坏）" message:rawErr.length ? rawErr : @"未知错误"];
            }
        });
    });
}

- (void)startExtractTo:(NSURL *)destURL {
    if (self.arcPath == nil) return;
    unsigned long long total = 0;
    for (NSDictionary *e in self.entries) if (![e[@"dir"] boolValue]) total += [e[@"size"] unsignedLongLongValue];
    unsigned long long freeB = [self freeDiskSpace];
    unsigned long long need = total * 2 + (32ULL << 20);
    if (freeB > 0 && freeB < need) {
        [self showErrorAlert:@"存储空间不足"
                      message:[NSString stringWithFormat:@"解压约需 %@ 空间（当前可用 %@）。请清理空间或改用「解压单个文件」。",
                               FKHuman(need), FKHuman(freeB)]];
        return;
    }
    NSString *arc = self.arcPath;
    NSString *pw = self.arcPw ?: @"";
    self.cancelableWork = YES;
    self.cancelRequested = NO;
    FKResetCancel();
    [self beginLongTask];
    [self setBusy:YES];
    self.pbBrowse.hidden = NO;
    self.pbBrowse.progress = 0;
    self.tvBrowseStatus.textColor = C_MUTED;
    self.tvBrowseStatus.text = @"正在解压…";
    // Start the destination folder's security scope before the (possibly long) extraction so
    // the permission cannot lapse while decoding to the cache.
    BOOL scoped = [destURL startAccessingSecurityScopedResource];
    uint64_t ts = (uint64_t)([[NSDate date] timeIntervalSince1970] * 1000.0);
    NSString *outDir = [[self cacheDir] stringByAppendingPathComponent:[NSString stringWithFormat:@"ex_%llu", ts]];
    FKProgressBlock prog = [self extractProgressBlock];
    __weak typeof(self) ws = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        NSError *err = nil;
        int64_t n = FKExtract(arc, outDir, pw, prog, &err);
        if (n < 0 || ws.cancelRequested) {
            if (scoped) [destURL stopAccessingSecurityScopedResource];
            if (n == -2 && !ws.cancelRequested) {
                NSString *rawErr = err.localizedDescription ?: @"未知错误";
                [[NSFileManager defaultManager] removeItemAtPath:outDir error:NULL];
                dispatch_async(dispatch_get_main_queue(), ^{
                    ws.pbBrowse.hidden = YES;
                    ws.cancelableWork = NO;
                    [ws endLongTask];
                    [ws setBusy:NO];
                    ws.tvBrowseStatus.textColor = C_RED;
                    ws.tvBrowseStatus.text = [@"解压失败：" stringByAppendingString:FKFriendlyError(rawErr)];
                    [ws showErrorAlert:@"解压失败" message:rawErr];
                });
                return;
            }
            [[NSFileManager defaultManager] removeItemAtPath:outDir error:NULL];
            dispatch_async(dispatch_get_main_queue(), ^{
                ws.pbBrowse.hidden = YES;
                ws.cancelableWork = NO;
                [ws endLongTask];
                [ws setBusy:NO];
                ws.tvBrowseStatus.textColor = C_MUTED;
                ws.tvBrowseStatus.text = @"已取消解压";
                [ws toast:@"已取消解压"];
            });
            return;
        }
        dispatch_async(dispatch_get_main_queue(), ^{
            ws.tvBrowseStatus.text = [NSString stringWithFormat:@"正在写入所选文件夹…（%lld 个文件）", n];
        });
        NSError *we = nil;
        NSInteger written = 0;
        BOOL localCancel = NO;
        @try {
            written = [ws copyDir:outDir toDir:destURL.path written:&written cancelled:&localCancel error:&we];
        } @catch (NSException *ex) {
            we = [NSError errorWithDomain:@"FuckCore" code:2 userInfo:@{NSLocalizedDescriptionKey: ex.reason ?: @"写入失败"}];
        }
        if (scoped) [destURL stopAccessingSecurityScopedResource];
        [[NSFileManager defaultManager] removeItemAtPath:outDir error:NULL];
        NSString *werr = we.localizedDescription;
        BOOL wasCancelled = localCancel || ws.cancelRequested;
        dispatch_async(dispatch_get_main_queue(), ^{
            ws.pbBrowse.hidden = YES;
            ws.cancelableWork = NO;
            [ws endLongTask];
            [ws setBusy:NO];
            if (wasCancelled) {
                ws.tvBrowseStatus.textColor = C_MUTED;
                ws.tvBrowseStatus.text = @"已取消解压（已写入的部分文件保留在目标文件夹）";
                [ws toast:@"已取消解压"];
            } else if (werr.length > 0) {
                NSString *shown = FKFriendlyError(werr);
                if (written > 0) shown = [shown stringByAppendingString:@"（出错前已写入的部分文件保留在目标文件夹）"];
                ws.tvBrowseStatus.textColor = C_RED;
                ws.tvBrowseStatus.text = [@"解压失败：" stringByAppendingString:shown];
                [ws showErrorAlert:@"解压失败" message:shown];
            } else if (written > 0) {
                ws.tvBrowseStatus.textColor = C_GREEN;
                ws.tvBrowseStatus.text = [NSString stringWithFormat:@"已解压 %ld 个文件到所选文件夹", (long)written];
                [ws showAlert:@"解压完成" message:[NSString stringWithFormat:@"共解压 %ld 个文件到所选文件夹。", (long)written]];
            } else {
                ws.tvBrowseStatus.textColor = C_GREEN;
                ws.tvBrowseStatus.text = @"压缩包内没有文件（空目录结构已创建，如有）";
                [ws showAlert:@"解压完成" message:@"没有文件可写出；如归档含空文件夹，其目录结构已创建。"];
            }
        });
    });
}

/// Copy extracted cache tree into destination dir. Returns files copied; sets *cancelled / *error.
- (NSInteger)copyDir:(NSString *)srcDir toDir:(NSString *)dstDir written:(NSInteger *)written
           cancelled:(BOOL *)cancelled error:(NSError **)error {
    NSFileManager *fm = [NSFileManager defaultManager];
    NSError *e = nil;
    if (![fm createDirectoryAtPath:dstDir withIntermediateDirectories:YES attributes:nil error:&e]) {
        if (error) *error = e ?: [NSError errorWithDomain:@"FuckCore" code:2 userInfo:@{NSLocalizedDescriptionKey: @"无法创建目标文件夹"}];
        return 0;
    }
    NSArray<NSString *> *names = [fm contentsOfDirectoryAtPath:srcDir error:&e];
    if (!names) {
        if (error) *error = e;
        return 0;
    }
    for (NSString *nm in names) {
        if (self.cancelRequested) {
            if (cancelled) *cancelled = YES;
            return 0;
        }
        NSString *s = [srcDir stringByAppendingPathComponent:nm];
        BOOL isDir = NO;
        [fm fileExistsAtPath:s isDirectory:&isDir];
        NSString *target = uniquePath(dstDir, nm);
        if (isDir) {
            [self copyDir:s toDir:target written:written cancelled:cancelled error:error];
            if (error && *error) return 0;
        } else {
            NSError *ce = nil;
            if (![fm copyItemAtPath:s toPath:target error:&ce]) {
                if (error) *error = ce;
                return 0;
            }
            if (written) (*written)++;
        }
    }
    return written ? *written : 0;
}

// ======================= save a single entry =======================

- (void)saveEntryAs:(NSDictionary *)e {
    if (!e) return;
    if (self.busy) { [self toast:@"有任务正在进行中，请稍候…"]; return; }
    long long size = [e[@"size"] longLongValue];
    if (size > 64LL * 1024 * 1024) { [self toast:@"条目过大（超过 64 MB），请用「解压全部到…」"]; return; }
    NSString *path = e[@"raw"] ?: e[@"path"];
    NSString *nm = FKSanitize([e[@"name"] length] ? e[@"name"] : @"file");
    self.pendingEntryName = nm;
    self.pendingEntrySize = (uint64_t)size;
    self.cancelableWork = YES;
    self.cancelRequested = NO;
    FKResetCancel();
    [self beginLongTask];
    [self setBusy:YES];
    self.pbBrowse.hidden = NO;
    self.pbBrowse.progress = 0;
    self.tvBrowseStatus.textColor = C_MUTED;
    self.tvBrowseStatus.text = [NSString stringWithFormat:@"正在提取 %@ … 0%%", e[@"name"] ?: nm];
    uint64_t ts = (uint64_t)([[NSDate date] timeIntervalSince1970] * 1000.0);
    NSString *saveDir = [[self cacheDir] stringByAppendingPathComponent:[NSString stringWithFormat:@"save_%llu", ts]];
    __weak typeof(self) ws = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        NSError *err = nil;
        FKProgressCancelBlock pb = ^BOOL(uint64_t done, uint64_t total) {
            if (ws.cancelRequested) return NO;
            int pct = total > 0 ? (int)((double)done * 100.0 / (double)total) : 0;
            if (pct > 100) pct = 100;
            float prog = total > 0 ? (float)((double)done / (double)total) : 0;
            dispatch_async(dispatch_get_main_queue(), ^{
                if (!ws.busy) return;
                ws.pbBrowse.progress = prog;
                if ([ws.tvBrowseStatus.text hasPrefix:@"正在取消"]) return;
                ws.tvBrowseStatus.text = [NSString stringWithFormat:@"正在提取 %@ … %d%%", e[@"name"] ?: nm, pct];
            });
            return YES;
        };
        NSData *d = FKPreviewCb(path, size > 0 ? (int64_t)size : 0, pb, &err);
        NSString *fail = nil;
        BOOL cancelled = NO;
        NSString *outPath = nil;
        if (!d) {
            fail = err.localizedDescription ?: @"没有读到内容";
            if ([fail.lowercaseString rangeOfString:@"cancel"].location != NSNotFound || ws.cancelRequested) cancelled = YES;
        } else if ((long long)d.length < size) {
            fail = [NSString stringWithFormat:@"提取不完整（%lu / %lld 字节）", (unsigned long)d.length, size];
        } else {
            NSFileManager *fm = [NSFileManager defaultManager];
            [fm createDirectoryAtPath:saveDir withIntermediateDirectories:YES attributes:nil error:NULL];
            outPath = [saveDir stringByAppendingPathComponent:nm];
            NSError *we = nil;
            if (![d writeToFile:outPath options:NSDataWritingAtomic error:&we]) {
                fail = we.localizedDescription ?: @"无法写入缓存文件";
            }
        }
        dispatch_async(dispatch_get_main_queue(), ^{
            ws.pbBrowse.hidden = YES;
            ws.cancelableWork = NO;
            if (cancelled) {
                [ws endLongTask];
                [ws setBusy:NO];
                [[NSFileManager defaultManager] removeItemAtPath:saveDir error:NULL];
                ws.tvBrowseStatus.textColor = C_MUTED;
                ws.tvBrowseStatus.text = @"已取消另存";
                [ws toast:@"已取消另存"];
                return;
            }
            if (fail.length > 0) {
                [ws endLongTask];
                [ws setBusy:NO];
                ws.tvBrowseStatus.textColor = C_RED;
                ws.tvBrowseStatus.text = [@"另存失败：" stringByAppendingString:FKFriendlyError(fail)];
                [ws showErrorAlert:@"另存失败" message:fail];
                return;
            }
            ws.pendingEntryCleanupPath = saveDir;
            [ws presentExportAt:[NSURL fileURLWithPath:outPath] kind:EXPORT_ENTRY];
        });
    });
}

// ======================= overflow menu =======================

- (void)showOverflowMenu:(UIButton *)sender {
    if (self.busy) { [self toast:@"有任务正在进行中，请稍候…"]; return; }
    UIAlertController *ac = [UIAlertController alertControllerWithTitle:nil message:nil preferredStyle:UIAlertControllerStyleActionSheet];
    __weak typeof(self) ws = self;
    [ac addAction:[UIAlertAction actionWithTitle:@"压缩报告（最近一次）" style:UIAlertActionStyleDefault handler:^(UIAlertAction *a) {
        [ws showAlert:@"压缩报告" message:ws.lastReport ?: @"还没有在本机完成过压缩。"];
    }]];
    [ac addAction:[UIAlertAction actionWithTitle:@"关于 Fuck压缩" style:UIAlertActionStyleDefault handler:^(UIAlertAction *a) { [ws showAbout]; }]];
    [ac addAction:[UIAlertAction actionWithTitle:@"使用帮助" style:UIAlertActionStyleDefault handler:^(UIAlertAction *a) { [ws showHelp]; }]];
    [ac addAction:[UIAlertAction actionWithTitle:@"取消" style:UIAlertActionStyleCancel handler:nil]];
    ac.popoverPresentationController.sourceView = sender;
    ac.popoverPresentationController.sourceRect = sender.bounds;
    [self presentModal:ac retries:40 failure:nil];
}

- (void)showAbout {
    NSString *build = [[NSBundle mainBundle] objectForInfoDictionaryKey:@"CFBundleVersion"] ?: @"?";
    NSString *msg = [NSString stringWithFormat:
                     @"v%@ (build %@) · iOS\n"
                     @"自研压缩引擎：FCM · FCM-Lite · LZC · BCJ · DEFLATE\n"
                     @"容器：.fuck（分段 payload）· zip · tar · tar.gz\n"
                     @"加密：XChaCha20-Poly1305 + Argon2id\n"
                     @"不联网 · 不申请任何权限 · 禁止商业使用（PolyForm Noncommercial 1.0.0）\n"
                     @"桌面版另提供 Windows / Linux 客户端", FKVersion(), build];
    [self showAlert:@"Fuck压缩" message:msg];
}

- (void)showHelp {
    NSString *msg =
        @"【压缩】添加文件或文件夹，选格式（.fuck / .zip / .tar.gz）与压缩方式（默认「均衡」，仅 .fuck 可选方式），可设密码（仅 .fuck），点「开始压缩」，完成后在系统保存框里选择保存位置。\n\n"
        @"【浏览 · 解压】打开压缩包后：点文件夹进入、点「..（上一级）」返回；点文件预览（文本 / 图片 / 十六进制）；长按文件可另存为单个文件。\n"
        @"「测试归档」把整包解到缓存并校验完整性：.fuck 校验 CRC32 + SHA-256，zip 校验 CRC32，tar.gz 校验 gzip CRC32，tar 格式没有校验和（仅检查结构）。「解压全部到…」选择目标文件夹后写出，可随时取消。\n"
        @"搜索框按名称或路径过滤条目；「排序」在 名称 / 大小 / 类型 间切换。\n\n"
        @"【其它】右上角 ⋮ 可查看最近一次压缩报告、关于与帮助。全部处理在本机完成，App 不联网、不需要任何权限。";
    [self showAlert:@"使用帮助" message:msg];
}

@end
