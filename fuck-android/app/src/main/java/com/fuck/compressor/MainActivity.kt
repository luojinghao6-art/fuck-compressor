package com.fuck.compressor

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Bundle
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.text.InputType
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.BaseAdapter
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ListView
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.ByteBuffer
import java.util.Locale

class MainActivity : Activity() {

    // ---------- colors (same palette as the Windows / Linux GUI) ----------
    private val C_BG = Color.parseColor("#EEF2F6")
    private val C_PANEL = Color.parseColor("#FFFFFF")
    private val C_SOFT = Color.parseColor("#F4F7FA")
    private val C_LINE = Color.parseColor("#D8E0E7")
    private val C_FG = Color.parseColor("#1F2D3D")
    private val C_MUTED = Color.parseColor("#5C6B7A")
    private val C_DIM = Color.parseColor("#8A99A8")
    private val C_BLUE = Color.parseColor("#1F5FBF")
    private val C_GREEN = Color.parseColor("#1FA04A")
    private val C_RED = Color.parseColor("#C0392B")
    private val C_AMBER = Color.parseColor("#C78A12")

    private fun ui(block: () -> Unit) {
        // Background threads may finish after the user left the Activity: never touch views or
        // show dialogs on a destroyed Activity (BadTokenException / window leak).
        if (isFinishing || isDestroyed) return
        runOnUiThread {
            if (!isFinishing && !isDestroyed) block()
        }
    }

    // ---------- state ----------
    data class PickedItem(val uri: Uri, val name: String, val isTree: Boolean)
    data class ArcEntry(val path: String, val name: String, val dir: Boolean, val size: Long, val method: String, val isUp: Boolean = false)

    private val picked = ArrayList<PickedItem>()
    private val entries = ArrayList<ArcEntry>()   // all archive entries
    private val shown = ArrayList<ArcEntry>()     // rows of the current folder / search result
    private val formats = arrayOf("fuck", "zip", "tgz")
    private val strategies = arrayOf("balanced", "size", "lzc", "store")
    private var fmtIdx = 0
    private var stratIdx = 0
    private var busy = false

    private var arcFile: File? = null
    private var arcPw = ""
    private var arcFormat = ""

    // pending args for compress after CREATE_DOCUMENT
    private var pendingFmt = "fuck"
    private var pendingStrat = "balanced"
    private var pendingPw = ""
    private var pendingExt = ".fuck"
    private var pendingOutTitle = ""
    private var pendingRecentUri: Uri? = null
    private var pendingSaveEntry: ArcEntry? = null
    private var arcCwd = ""          // current folder inside the archive ("" = root, else "dir/sub/")
    private var searchQuery = ""
    private var sortMode = 0         // 0 name, 1 size desc, 2 type
    private var lastReport: String? = null
    private var cancelableWork = false
    private var cancelRequested = false

    private class CancelledByUser : RuntimeException("cancelled")

    // ---------- views ----------
    private lateinit var pageCompress: View
    private lateinit var pageBrowse: View
    private lateinit var appHeader: LinearLayout
    private lateinit var tabCompress: TextView
    private lateinit var tabBrowse: TextView
    private lateinit var tvInputs: TextView
    private val fmtChips = ArrayList<TextView>()
    private val stratChips = ArrayList<TextView>()
    private lateinit var etPw: EditText
    private lateinit var btnCompress: Button
    private lateinit var pbCompress: ProgressBar
    private lateinit var tvCompressStatus: TextView
    private lateinit var btnOpenArc: Button
    private lateinit var tvArcInfo: TextView
    private lateinit var lvEntries: ListView
    private lateinit var btnExtract: Button
    private lateinit var pbBrowse: ProgressBar
    private lateinit var tvBrowseStatus: TextView
    private lateinit var btnTest: Button
    private lateinit var btnCancel: Button
    private lateinit var etSearch: EditText
    private lateinit var btnSort: Button
    private lateinit var recentBox: LinearLayout
    private lateinit var adapter: EntryAdapter

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Android 15+ (targetSdk 35+) forces edge-to-edge and ignores statusBarColor; below 35
        // the classic colored status bar + white navigation bar still apply.
        val sdk = android.os.Build.VERSION.SDK_INT
        if (sdk < 35) {
            window.statusBarColor = C_BLUE
            window.navigationBarColor = Color.WHITE
        }

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(C_BG)
        }
        appHeader = buildHeader()
        root.addView(appHeader)
        root.addView(buildTabs())

        val content = FrameLayout(this)
        root.addView(content, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))

        pageCompress = buildCompressPage()
        pageBrowse = buildBrowsePage()
        content.addView(pageCompress, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        content.addView(pageBrowse, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        pageBrowse.visibility = View.GONE

        setContentView(root)
        // Navigation-bar icons (after setContentView: the insets controller needs the decor view):
        // dark icons on the light bottom strip. On API < 35 the navigation bar is white; on 35+
        // edge-to-edge the strip is the light app background.
        val lightNavFlag = android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        if (sdk >= 30) {
            window.insetsController?.setSystemBarsAppearance(lightNavFlag, lightNavFlag)
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = android.view.View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
        }
        if (sdk >= 35) {
            // Edge-to-edge: let the blue header extend behind the status bar (white icons) and
            // keep the content above the navigation bar.
            root.setOnApplyWindowInsetsListener { v, insets ->
                val bars = insets.getInsets(android.view.WindowInsets.Type.systemBars())
                appHeader.setPadding(dp(14), dp(10) + bars.top, dp(14), dp(10))
                v.setPadding(0, 0, 0, bars.bottom)
                insets
            }
        }
        refreshPicked()
        refreshSortLabel()
        refreshRecentUi()
        setBusy(false)
    }

    override fun onDestroy() {
        // Never block the main thread on the SESSION lock (a preview may hold it for seconds):
        // close the session and drop the cached archive copy on a background thread.
        val dir = File(cacheDir, "arc")
        Thread {
            try { Native.nativeClose() } catch (_: Throwable) {}
            try { dir.listFiles()?.forEach { it.delete() } } catch (_: Throwable) {}
        }.start()
        super.onDestroy()
    }

    // ======================= UI builders =======================

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density + 0.5f).toInt()

    private fun rounded(fill: Int, radiusDp: Int, stroke: Int? = null, strokeDp: Float = 1f): GradientDrawable =
        GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = dp(radiusDp).toFloat()
            setColor(fill)
            if (stroke != null) setStroke(dp(strokeDp.toInt()).coerceAtLeast(1), stroke)
        }

    private fun textView(s: String, sizeSp: Float, color: Int, bold: Boolean = false): TextView =
        TextView(this).apply {
            text = s
            setTextSize(TypedValue.COMPLEX_UNIT_SP, sizeSp)
            setTextColor(color)
            if (bold) setTypeface(typeface, Typeface.BOLD)
            gravity = Gravity.CENTER_VERTICAL
        }

    private fun buildHeader(): LinearLayout {
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(C_BLUE)
            setPadding(dp(14), dp(10), dp(14), dp(10))
        }
        val icon = ImageView(this).apply {
            setImageResource(R.mipmap.ic_launcher)
            layoutParams = LinearLayout.LayoutParams(dp(34), dp(34))
        }
        bar.addView(icon)
        val title = textView("Fuck压缩", 18f, Color.WHITE, true)
        title.setPadding(dp(10), 0, 0, 0)
        bar.addView(title, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        val ver = try { Native.nativeVersion() } catch (_: Throwable) { "0.4.0" }
        bar.addView(textView("v$ver", 12f, Color.parseColor("#CBDCF7")))
        val menuBtn = textView("⋮", 20f, Color.WHITE).apply {
            setPadding(dp(14), 0, dp(2), dp(6))
            setOnClickListener { showOverflowMenu(it) }
        }
        bar.addView(menuBtn)
        return bar
    }

    private fun showOverflowMenu(anchor: View) {
        val pm = android.widget.PopupMenu(this, anchor)
        pm.menu.add(0, 1, 0, "压缩报告（最近一次）")
        pm.menu.add(0, 2, 1, "关于 Fuck压缩")
        pm.menu.add(0, 3, 2, "使用帮助")
        pm.setOnMenuItemClickListener { item ->
            when (item.itemId) {
                1 -> {
                    val r = lastReport
                    AlertDialog.Builder(this)
                        .setTitle("压缩报告")
                        .setMessage(r ?: "还没有在本机完成过压缩。")
                        .setPositiveButton("确定", null)
                        .show()
                }
                2 -> showAbout()
                3 -> showHelp()
            }
            true
        }
        pm.show()
    }

    private fun showAbout() {
        val ver = try { Native.nativeVersion() } catch (_: Throwable) { "?" }
        val box = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; gravity = Gravity.CENTER_HORIZONTAL; setPadding(dp(20), dp(18), dp(20), dp(4)) }
        val iv = ImageView(this).apply { setImageResource(R.mipmap.ic_launcher) }
        box.addView(iv, LinearLayout.LayoutParams(dp(72), dp(72)))
        box.addView(textView("Fuck压缩", 18f, C_FG, true).apply { setPadding(0, dp(8), 0, dp(2)) })
        box.addView(textView("v$ver · Android", 12.5f, C_MUTED))
        box.addView(
            textView(
                "自研压缩引擎：FCM · FCM-Lite · LZC · BCJ · DEFLATE\n容器：.fuck（分段 payload）· zip · tar · tar.gz\n加密：XChaCha20-Poly1305 + Argon2id\n不联网 · 不申请任何权限 · MIT License\n桌面版另提供 Windows / Linux 客户端",
                12.5f, C_MUTED
            ).apply { setPadding(0, dp(12), 0, 0); setLineSpacing(0f, 1.25f) }
        )
        AlertDialog.Builder(this).setView(box).setPositiveButton("关闭", null).show()
    }

    private fun showHelp() {
        AlertDialog.Builder(this)
            .setTitle("使用帮助")
            .setMessage(
                "【压缩】添加文件或文件夹，选格式（.fuck / .zip / .tar.gz）与压缩方式（默认「均衡」），可设密码（仅 .fuck），点「开始压缩」后选择保存位置。\n\n" +
                    "【浏览 · 解压】打开压缩包后：点文件夹进入、点「..（上一级）」返回；点文件预览（文本 / 图片 / 十六进制）；长按文件可另存为单个文件。\n" +
                    "「测试归档」把整包解到缓存并逐个校验 CRC32 + SHA-256；「解压全部到…」选择目标文件夹后写出，可随时取消。\n" +
                    "搜索框按名称或路径过滤条目；「排序」在 名称 / 大小 / 类型 间切换。\n\n" +
                    "【其它】右上角 ⋮ 可查看最近一次压缩报告、关于与帮助。全部处理在本机完成，App 不联网、不需要任何权限。"
            )
            .setPositiveButton("好的", null)
            .show()
    }

    private fun buildTabs(): View {
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setBackgroundColor(C_PANEL)
            setPadding(dp(8), dp(4), dp(8), dp(4))
        }
        tabCompress = textView("压缩", 15f, C_BLUE, true).apply {
            gravity = Gravity.CENTER
            setPadding(0, dp(8), 0, dp(8))
            setOnClickListener { selectTab(0) }
        }
        tabBrowse = textView("浏览 · 解压", 15f, C_MUTED, false).apply {
            gravity = Gravity.CENTER
            setPadding(0, dp(8), 0, dp(8))
            setOnClickListener { selectTab(1) }
        }
        bar.addView(tabCompress, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        bar.addView(tabBrowse, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        val line = View(this).apply { setBackgroundColor(C_LINE) }
        val col = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        col.addView(bar)
        col.addView(line, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(1)))
        return col
    }

    private fun selectTab(i: Int) {
        if (i == 0) {
            pageCompress.visibility = View.VISIBLE
            pageBrowse.visibility = View.GONE
            tabCompress.setTextColor(C_BLUE); tabCompress.setTypeface(tabCompress.typeface, Typeface.BOLD)
            tabBrowse.setTextColor(C_MUTED); tabBrowse.setTypeface(tabBrowse.typeface, Typeface.NORMAL)
        } else {
            pageCompress.visibility = View.GONE
            pageBrowse.visibility = View.VISIBLE
            tabBrowse.setTextColor(C_BLUE); tabBrowse.setTypeface(tabBrowse.typeface, Typeface.BOLD)
            tabCompress.setTextColor(C_MUTED); tabCompress.setTypeface(tabCompress.typeface, Typeface.NORMAL)
        }
    }

    private fun card(title: String? = null): LinearLayout {
        val outer = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = rounded(C_PANEL, 10, C_LINE)
            setPadding(dp(14), dp(12), dp(14), dp(12))
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                bottomMargin = dp(10)
            }
        }
        if (title != null) {
            outer.addView(textView(title, 13f, C_MUTED, true).apply { setPadding(0, 0, 0, dp(6)) })
        }
        return outer
    }

    private fun smallButton(label: String): Button =
        Button(this).apply {
            text = label
            isAllCaps = false
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            setTextColor(C_BLUE)
            background = rounded(C_SOFT, 8, C_LINE)
            stateListAnimator = null
            minHeight = 0; minimumHeight = 0
            setPadding(dp(12), dp(8), dp(12), dp(8))
        }

    private fun bigButton(label: String): Button =
        Button(this).apply {
            text = label
            isAllCaps = false
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
            setTextColor(Color.WHITE)
            setTypeface(typeface, Typeface.BOLD)
            background = rounded(C_BLUE, 10)
            stateListAnimator = null
            minHeight = dp(46); minimumHeight = dp(46)
        }

    private fun chip(label: String, onPick: () -> Unit): TextView =
        TextView(this).apply {
            text = label
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            gravity = Gravity.CENTER
            setPadding(dp(10), dp(7), dp(10), dp(7))
            setOnClickListener { onPick() }
        }

    private fun styleChips(chips: List<TextView>, selected: Int) {
        chips.forEachIndexed { i, tv ->
            if (i == selected) {
                tv.setTextColor(Color.WHITE)
                tv.background = rounded(C_BLUE, 16)
                tv.setTypeface(tv.typeface, Typeface.BOLD)
            } else {
                tv.setTextColor(C_FG)
                tv.background = rounded(C_SOFT, 16, C_LINE)
                tv.setTypeface(tv.typeface, Typeface.NORMAL)
            }
        }
    }

    private fun buildCompressPage(): View {
        val scroll = ScrollView(this)
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(12), dp(12), dp(12), dp(12))
        }
        scroll.addView(box)

        // ---- inputs card ----
        val c1 = card("要压缩的内容")
        val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        val bFiles = smallButton("添加文件")
        bFiles.setOnClickListener { pickFiles() }
        row.addView(bFiles)
        val bFolder = smallButton("添加文件夹").apply {
            setOnClickListener { pickFolder() }
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { leftMargin = dp(8) }
        }
        row.addView(bFolder)
        val bClear = smallButton("清空").apply {
            setOnClickListener {
                if (busy) { toast("有任务正在进行中，请稍候…"); return@setOnClickListener }
                picked.clear(); refreshPicked()
            }
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { leftMargin = dp(8) }
        }
        row.addView(bClear)
        c1.addView(row)
        tvInputs = textView("还没有选择要压缩的文件或文件夹", 12.5f, C_DIM).apply {
            setPadding(0, dp(8), 0, 0)
            setLineSpacing(0f, 1.15f)
        }
        c1.addView(tvInputs)
        box.addView(c1)

        // ---- options card ----
        val c2 = card("选项")
        c2.addView(textView("压缩格式", 12.5f, C_MUTED))
        val fmtRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; setPadding(0, dp(6), 0, dp(10)) }
        listOf(".fuck 自研", ".zip", ".tar.gz").forEachIndexed { i, label ->
            val c = chip(label) {
                fmtIdx = i
                styleChips(fmtChips, fmtIdx)
                // keep any typed password (field is disabled for non-.fuck so that pressing
                // 开始压缩 shows the "密码只支持 .fuck" warning instead of silently dropping it)
                etPw.isEnabled = (i == 0)
            }
            fmtChips.add(c)
            fmtRow.addView(c, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { rightMargin = dp(8) })
        }
        c2.addView(fmtRow)

        c2.addView(textView("压缩方式", 12.5f, C_MUTED))
        val stratRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; setPadding(0, dp(6), 0, dp(10)) }
        listOf("均衡·推荐", "极限", "快一点", "不压缩").forEachIndexed { i, label ->
            val c = chip(label) {
                stratIdx = i
                styleChips(stratChips, stratIdx)
            }
            c.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12.5f)
            c.setPadding(dp(4), dp(7), dp(4), dp(7))
            c.maxLines = 1
            stratChips.add(c)
            stratRow.addView(c, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                if (i > 0) leftMargin = dp(6)
            })
        }
        c2.addView(stratRow)

        c2.addView(textView("密码（可选，仅 .fuck 支持加密）", 12.5f, C_MUTED))
        etPw = EditText(this).apply {
            hint = "留空即不加密"
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            setSingleLine()
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
            // setSingleLine() resets the input type, so apply the mask explicitly afterwards
            transformationMethod = android.text.method.PasswordTransformationMethod.getInstance()
            background = rounded(C_SOFT, 8, C_LINE)
            setPadding(dp(10), dp(8), dp(10), dp(8))
        }
        c2.addView(etPw, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(6) })
        c2.addView(textView("提示：所选内容会先复制到应用缓存再压缩，临时空间约需等于原始大小。", 11.5f, C_DIM).apply {
            setPadding(0, dp(8), 0, 0)
            setLineSpacing(0f, 1.15f)
        })
        box.addView(c2)

        // ---- action card ----
        val c3 = card()
        btnCompress = bigButton("开始压缩")
        btnCompress.setOnClickListener { onCompressClicked() }
        c3.addView(btnCompress, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        pbCompress = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 1000
            visibility = View.INVISIBLE
            progressTintList = android.content.res.ColorStateList.valueOf(C_BLUE)
        }
        c3.addView(pbCompress, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(8)).apply { topMargin = dp(10) })
        tvCompressStatus = textView("选择文件/文件夹，选好格式和方式后点「开始压缩」", 12.5f, C_MUTED).apply {
            setLineSpacing(0f, 1.15f)
        }
        c3.addView(tvCompressStatus, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(8) })
        box.addView(c3)

        styleChips(fmtChips, fmtIdx)
        styleChips(stratChips, stratIdx)
        return scroll
    }

    private fun buildBrowsePage(): View {
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(12), dp(12), dp(12), dp(12))
        }
        val c1 = card()
        val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL }
        btnOpenArc = smallButton("打开压缩包")
        btnOpenArc.setTypeface(btnOpenArc.typeface, Typeface.BOLD)
        btnOpenArc.setTextColor(Color.WHITE)
        btnOpenArc.background = rounded(C_BLUE, 8)
        btnOpenArc.setOnClickListener { pickArchive() }
        row.addView(btnOpenArc)
        tvArcInfo = textView("支持 .fuck / .zip / .tar / .tar.gz", 12.5f, C_MUTED).apply {
            setPadding(dp(10), 0, 0, 0)
            setLineSpacing(0f, 1.15f)
        }
        row.addView(tvArcInfo, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        c1.addView(row)
        // search + sort tools (used while an archive is open)
        val tools = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL; setPadding(0, dp(8), 0, 0) }
        etSearch = EditText(this).apply {
            hint = "搜索条目（名称/路径）"
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            setSingleLine()
            background = rounded(C_SOFT, 8, C_LINE)
            setPadding(dp(10), dp(7), dp(10), dp(7))
            addTextChangedListener(object : android.text.TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
                override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
                override fun afterTextChanged(s: android.text.Editable?) {
                    val q = s?.toString() ?: ""
                    if (q == searchQuery) return
                    searchQuery = q
                    if (entries.isNotEmpty()) rebuildBrowseList()
                }
            })
        }
        tools.addView(etSearch, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        btnSort = smallButton("排序：名称").apply {
            setOnClickListener { sortMode = (sortMode + 1) % 3; refreshSortLabel(); rebuildBrowseList() }
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { leftMargin = dp(6) }
        }
        tools.addView(btnSort)
        c1.addView(tools)
        box.addView(c1)

        recentBox = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; visibility = View.GONE }
        box.addView(recentBox)

        val listCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = rounded(C_PANEL, 10, C_LINE)
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f)
        }
        lvEntries = ListView(this).apply {
            divider = null
            dividerHeight = 0
            clipToPadding = false
            setPadding(0, dp(4), 0, dp(4))
            setBackgroundColor(Color.TRANSPARENT)
        }
        adapter = EntryAdapter()
        lvEntries.adapter = adapter
        lvEntries.setOnItemClickListener { _, _, position, _ ->
            val e = shown.getOrNull(position) ?: return@setOnItemClickListener
            when {
                e.isUp -> browseUp()
                e.dir -> {
                    arcCwd = if (e.path.endsWith("/")) e.path else e.path + "/"
                    searchQuery = ""
                    etSearch.setText("")
                    rebuildBrowseList()
                }
                else -> previewEntry(e)
            }
        }
        lvEntries.setOnItemLongClickListener { _, _, position, _ ->
            val e = shown.getOrNull(position) ?: return@setOnItemLongClickListener false
            if (e.dir) return@setOnItemLongClickListener false
            AlertDialog.Builder(this)
                .setTitle(e.name)
                .setItems(arrayOf("预览", "另存为…")) { _, which ->
                    if (which == 0) previewEntry(e) else saveEntryAsDialog(e)
                }
                .show()
            true
        }
        listCard.addView(lvEntries, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))
        box.addView(listCard)

        val c2 = card()
        btnExtract = bigButton("解压全部到…")
        btnExtract.setOnClickListener { onExtractClicked() }
        c2.addView(btnExtract, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        val actRow = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; setPadding(0, dp(8), 0, 0) }
        btnTest = smallButton("测试归档（校验哈希）").apply {
            setOnClickListener { onTestClicked() }
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        actRow.addView(btnTest)
        btnCancel = smallButton("取消").apply {
            setTextColor(C_RED)
            visibility = View.GONE
            setOnClickListener {
                if (busy) {
                    cancelRequested = true
                    try { Native.nativeCancelExtract() } catch (_: Throwable) {}
                    tvBrowseStatus.text = "正在取消…"
                }
            }
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { leftMargin = dp(8) }
        }
        actRow.addView(btnCancel)
        c2.addView(actRow)
        pbBrowse = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 1000
            visibility = View.INVISIBLE
            progressTintList = android.content.res.ColorStateList.valueOf(C_BLUE)
        }
        c2.addView(pbBrowse, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(8)).apply { topMargin = dp(10) })
        tvBrowseStatus = textView("打开压缩包后，点条目预览；或解压全部到所选文件夹", 12.5f, C_MUTED).apply {
            setLineSpacing(0f, 1.15f)
        }
        c2.addView(tvBrowseStatus, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(8) })
        box.addView(c2)
        return box
    }

    // ======================= browse list helpers =======================

    private fun refreshSortLabel() {
        if (::btnSort.isInitialized) {
            btnSort.text = when (sortMode) { 0 -> "排序：名称"; 1 -> "排序：大小"; else -> "排序：类型" }
        }
    }

    private fun entryExt(e: ArcEntry): String = e.name.substringAfterLast('.', "").lowercase()

    private fun sortEntries(list: List<ArcEntry>): List<ArcEntry> = when (sortMode) {
        1 -> list.sortedWith(compareByDescending<ArcEntry> { it.size }.thenBy { it.name.lowercase() })
        2 -> list.sortedWith(compareBy<ArcEntry> { entryExt(it) }.thenBy { it.name.lowercase() })
        else -> list.sortedBy { it.name.lowercase() }
    }

    private fun browseUp() {
        if (arcCwd.isEmpty()) return
        val trimmed = arcCwd.trimEnd('/')
        val idx = trimmed.lastIndexOf('/')
        arcCwd = if (idx < 0) "" else trimmed.substring(0, idx + 1)
        rebuildBrowseList()
    }

    /** Rebuild the visible rows: search results (flat) or the current folder's children. */
    private fun rebuildBrowseList() {
        shown.clear()
        if (entries.isEmpty()) {
            if (::tvArcInfo.isInitialized && arcFile == null) {
                tvArcInfo.text = "支持 .fuck / .zip / .tar / .tar.gz"
            }
            refreshRecentUi()
            adapter.notifyDataSetChanged()
            return
        }
        refreshRecentUi()
        val q = searchQuery.trim().lowercase()
        if (q.isNotEmpty()) {
            shown.addAll(sortEntries(entries.filter { it.path.lowercase().contains(q) }))
            tvArcInfo.text = "${arcFile?.name ?: ""} · 搜索「${searchQuery.trim()}」：${shown.size} 条"
        } else {
            val dirs = LinkedHashMap<String, ArcEntry>()
            val files = ArrayList<ArcEntry>()
            for (e in entries) {
                if (!e.path.startsWith(arcCwd) || e.path.length <= arcCwd.length) continue
                val rest = e.path.substring(arcCwd.length)
                if (rest.isEmpty()) continue
                if (rest.endsWith("/")) {
                    val nm = rest.trimEnd('/')
                    if (nm.isNotEmpty() && !nm.contains('/')) {
                        dirs.putIfAbsent(nm, ArcEntry(arcCwd + nm + "/", nm, true, 0, e.method))
                    }
                } else if (rest.contains('/')) {
                    val d = rest.substringBefore('/')
                    if (d.isNotEmpty()) dirs.putIfAbsent(d, ArcEntry(arcCwd + d + "/", d, true, 0, ""))
                } else if (e.dir) {
                    dirs.putIfAbsent(rest, ArcEntry(arcCwd + rest + "/", rest, true, 0, e.method))
                } else {
                    files.add(ArcEntry(e.path, rest, false, e.size, e.method))
                }
            }
            if (arcCwd.isNotEmpty()) shown.add(ArcEntry("..", "..（上一级）", true, 0, "", isUp = true))
            shown.addAll(sortEntries(dirs.values.toList()))
            shown.addAll(sortEntries(files))
            val where = if (arcCwd.isEmpty()) "/" else "/" + arcCwd.trimEnd('/')
            tvArcInfo.text = "${arcFile?.name ?: ""} · $arcFormat · ${entries.size} 条 · 位置 $where" + if (arcPw.isNotEmpty()) " · 已加密" else ""
        }
        adapter.notifyDataSetChanged()
    }

    // ---------- recent archives (SharedPreferences, persistable SAF grants) ----------

    private fun recentList(): MutableList<Pair<String, String>> {
        val out = ArrayList<Pair<String, String>>()
        try {
            val arr = org.json.JSONArray(getSharedPreferences("fuck", MODE_PRIVATE).getString("recent", "[]"))
            for (i in 0 until arr.length()) {
                val o = arr.getJSONObject(i)
                out.add(o.optString("name") to o.optString("uri"))
            }
        } catch (_: Throwable) {}
        return out
    }

    private fun rememberRecent(name: String, uri: String) {
        if (uri.isEmpty()) return
        val list = recentList().filter { it.second != uri }.toMutableList()
        list.add(0, name to uri)
        while (list.size > 8) list.removeAt(list.size - 1)
        val arr = org.json.JSONArray()
        for ((n, u) in list) arr.put(JSONObject().put("name", n).put("uri", u))
        getSharedPreferences("fuck", MODE_PRIVATE).edit().putString("recent", arr.toString()).apply()
    }

    private fun refreshRecentUi() {
        if (!::recentBox.isInitialized) return
        recentBox.removeAllViews()
        if (arcFile != null) {
            recentBox.visibility = View.GONE
            return
        }
        val recent = recentList()
        if (recent.isEmpty()) {
            recentBox.visibility = View.GONE
            return
        }
        recentBox.visibility = View.VISIBLE
        val cardV = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = rounded(C_PANEL, 10, C_LINE)
            setPadding(dp(14), dp(10), dp(14), dp(8))
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { bottomMargin = dp(10) }
        }
        val head = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL }
        head.addView(textView("最近打开", 13f, C_MUTED, true), LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        head.addView(textView("清除", 12f, C_BLUE).apply {
            setPadding(dp(8), 0, 0, 0)
            setOnClickListener {
                getSharedPreferences("fuck", MODE_PRIVATE).edit().remove("recent").apply()
                refreshRecentUi()
            }
        })
        cardV.addView(head)
        for ((n, u) in recent.take(5)) {
            cardV.addView(textView("▸ $n", 13.5f, C_FG).apply {
                setPadding(0, dp(8), 0, dp(8))
                maxLines = 1
                ellipsize = android.text.TextUtils.TruncateAt.MIDDLE
                setOnClickListener {
                    if (busy) { toast("有任务正在进行中，请稍候…"); return@setOnClickListener }
                    openArchiveUri(Uri.parse(u))
                }
            })
        }
        recentBox.addView(cardV)
    }

    // ======================= helpers =======================

    private fun toast(s: String) = Toast.makeText(this, s, Toast.LENGTH_SHORT).show()

    private fun showError(title: String, msg: String) {
        AlertDialog.Builder(this)
            .setTitle(title)
            .setMessage(friendlyError(msg))
            .setPositiveButton("确定", null)
            .show()
    }

    /** Map common English core error texts to Chinese; unknown texts are returned unchanged. */
    private fun friendlyError(raw: String): String {
        val l = raw.lowercase()
        fun has(vararg k: String) = k.any { l.contains(it) }
        return when {
            has("decrypt failed") -> "解密失败：密码错误或压缩包已损坏"
            has("wrong password") -> "密码错误"
            l.contains("password") && has("required") -> "需要输入密码"
            has("unsupported version") -> "不支持的存档版本（旧版本存档请用对应版本打开，或重新压缩）"
            has("unsupported") && has("format", "magic") -> "不是支持的压缩包格式"
            has("bad magic", "too small for header", "truncated", "too short") -> "压缩包不完整或已损坏"
            has("header checksum", "integrity check", "crc mismatch", "sha256 mismatch", "corrupted") -> "数据校验失败：压缩包已损坏"
            has("unsafe archive path", "refusing to extract", "path traversal", "empty archive path") -> "压缩包内含有不安全的路径，已拒绝解压"
            has("zip64") -> "不支持 zip64 压缩包（或压缩包已损坏）"
            has("entry not found", "not found", "no such file", "os error 2") -> "找不到文件或条目"
            has("cannot open", "cannot read", "permission denied", "os error 13") -> "无法读取文件（没有权限或文件已被移走）"
            has("cannot create", "cannot write", "no space", "os error 28") -> "无法写入文件（存储空间不足或目录不可写）"
            has("out of range", "offset overflow", "length overflow", "size mismatch", "raw length mismatch", "bad octal") -> "压缩包结构异常（数据损坏）"
            has("cancelled", "canceled") -> "已取消"
            else -> raw
        }
    }

    private fun setBusy(b: Boolean) {
        busy = b
        if (::btnCompress.isInitialized) {
            btnCompress.isEnabled = !b
            btnCompress.alpha = if (b) 0.45f else 1f
        }
        if (::btnExtract.isInitialized) {
            val can = !b && arcFile != null
            btnExtract.isEnabled = can
            btnExtract.alpha = if (can) 1f else 0.45f
        }
        if (::btnTest.isInitialized) {
            val can = !b && arcFile != null
            btnTest.isEnabled = can
            btnTest.alpha = if (can) 1f else 0.45f
        }
        if (::btnOpenArc.isInitialized) {
            btnOpenArc.isEnabled = !b
            btnOpenArc.alpha = if (b) 0.45f else 1f
        }
        if (::btnSort.isInitialized) {
            btnSort.isEnabled = !b
            btnSort.alpha = if (b) 0.45f else 1f
        }
        if (::etSearch.isInitialized) etSearch.isEnabled = !b
        if (::btnCancel.isInitialized) btnCancel.visibility = if (b && cancelableWork) View.VISIBLE else View.GONE
        if (::lvEntries.isInitialized) lvEntries.isEnabled = !b
    }

    private fun human(n: Long): String = when {
        n < 1024 -> "$n B"
        n < 1024L * 1024 -> String.format(Locale.US, "%.1f KB", n / 1024.0)
        n < 1024L * 1024 * 1024 -> String.format(Locale.US, "%.2f MB", n / (1024.0 * 1024.0))
        else -> String.format(Locale.US, "%.2f GB", n / (1024.0 * 1024.0 * 1024.0))
    }

    private fun sanitize(name: String): String {
        var s = name.replace(Regex("[\\\\/:*?\"<>|\\x00-\\x1f]"), "_").trim()
        while (s.endsWith(".") || s.endsWith(" ")) s = s.dropLast(1)
        if (s.isEmpty() || s == "." || s == "..") s = "item"
        return s
    }

    private fun uniqueFile(dir: File, name: String): File {
        var f = File(dir, name)
        if (!f.exists()) return f
        val dot = name.lastIndexOf('.')
        val base = if (dot > 0) name.substring(0, dot) else name
        val ext = if (dot > 0) name.substring(dot) else ""
        var i = 1
        while (true) {
            f = File(dir, "${base}_$i$ext")
            if (!f.exists()) return f
            i++
        }
    }

    private fun displayName(uri: Uri): String {
        var name: String? = null
        try {
            contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) name = c.getString(0)
            }
        } catch (_: Exception) {}
        if (name.isNullOrEmpty()) name = uri.lastPathSegment?.substringAfterLast('/') ?: "file"
        return name!!
    }

    private fun copyUriToFile(uri: Uri, out: File) {
        val input = contentResolver.openInputStream(uri) ?: throw IOException("无法读取：${displayName(uri)}")
        input.use { ins -> FileOutputStream(out).use { outs -> ins.copyTo(outs, 1 shl 16) } }
    }

    private fun copyTreeChildren(treeUri: Uri, parentDocId: String, destDir: File) {
        destDir.mkdirs()
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
        )
        val c = contentResolver.query(childrenUri, projection, null, null, null)
            ?: throw IOException("无法读取文件夹内容（权限不足或文件夹已删除）")
        c.use {
            while (c.moveToNext()) {
                val id = c.getString(0) ?: continue
                val name = sanitize(c.getString(1) ?: "file")
                val mime = c.getString(2)
                if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
                    copyTreeChildren(treeUri, id, File(destDir, name))
                } else {
                    val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, id)
                    copyUriToFile(docUri, uniqueFile(destDir, name))
                }
            }
        }
    }

    // ======================= compress flow =======================

    private fun refreshPicked() {
        if (picked.isEmpty()) {
            tvInputs.text = "还没有选择要压缩的文件或文件夹"
            tvInputs.setTextColor(C_DIM)
            return
        }
        val sb = StringBuilder()
        sb.append("已选 ${picked.size} 项：\n")
        picked.take(6).forEach { sb.append(" · ${it.name}${if (it.isTree) "（文件夹）" else ""}\n") }
        if (picked.size > 6) sb.append(" … 还有 ${picked.size - 6} 项")
        tvInputs.text = sb.toString().trimEnd('\n')
        tvInputs.setTextColor(C_FG)
    }

    private fun pickFiles() {
        if (busy) return
        val i = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "*/*"
            putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
        }
        startActivityForResult(i, REQ_FILES)
    }

    private fun pickFolder() {
        if (busy) return
        startActivityForResult(Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), REQ_TREE_IN)
    }

    private fun onCompressClicked() {
        if (busy) return
        if (picked.isEmpty()) { toast("先添加要压缩的文件或文件夹"); return }
        val fmt = formats[fmtIdx]
        val pw = etPw.text.toString()
        if (pw.isNotEmpty() && fmt != "fuck") { toast("密码只支持 .fuck 格式，请改格式或清空密码"); return }
        pendingFmt = fmt
        pendingStrat = strategies[stratIdx]
        pendingPw = pw
        pendingExt = when (fmt) { "fuck" -> ".fuck"; "zip" -> ".zip"; else -> ".tar.gz" }
        var base = picked[0].name
        if (picked.size == 1 && !picked[0].isTree) {
            val dot = base.lastIndexOf('.')
            if (dot > 0) base = base.substring(0, dot)
        }
        val title = sanitize(base) + pendingExt
        pendingOutTitle = title
        val i = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "application/octet-stream"
            putExtra(Intent.EXTRA_TITLE, title)
            // default to Downloads so the archive is not created inside the folder being compressed
            putExtra(
                "android.provider.extra.INITIAL_URI",
                Uri.parse("content://com.android.externalstorage.documents/document/primary%3ADownload"),
            )
        }
        startActivityForResult(i, REQ_CREATE)
    }

    private fun startCompress(destUri: Uri) {
        val snapshot = ArrayList(picked)
        val fmt = pendingFmt
        val strat = pendingStrat
        val pw = pendingPw
        val ext = pendingExt
        val stratIdxSnap = stratIdx
        val outTitle = pendingOutTitle
        setBusy(true)
        pbCompress.visibility = View.VISIBLE
        pbCompress.progress = 0
        tvCompressStatus.setTextColor(C_MUTED)
        tvCompressStatus.text = "正在复制到应用缓存…"
        Thread {
            val stage = File(cacheDir, "stage_${System.currentTimeMillis()}")
            val outFile = File(cacheDir, "out_${System.currentTimeMillis()}$ext")
            try {
                stage.mkdirs()
                val inputs = ArrayList<String>()
                for (item in snapshot) {
                    if (!item.isTree) {
                        val f = uniqueFile(stage, sanitize(item.name))
                        copyUriToFile(item.uri, f)
                        inputs.add(f.absolutePath)
                    } else {
                        val dir = File(stage, sanitize(item.name))
                        dir.mkdirs()
                        copyTreeChildren(item.uri, DocumentsContract.getTreeDocumentId(item.uri), dir)
                        inputs.add(dir.absolutePath)
                    }
                }
                ui { pbCompress.progress = 0; tvCompressStatus.text = "正在压缩… 0%" }
                val t0 = System.currentTimeMillis()
                val progress = object : Native.Progress {
                    private var last = 0L
                    override fun onProgress(done: Long, total: Long) {
                        val now = System.currentTimeMillis()
                        if (now - last < 80 && done < total) return
                        last = now
                        val pct = if (total > 0) (done * 100 / total).toInt().coerceIn(0, 100) else 0
                        val secs = ((now - t0) / 1000.0).coerceAtLeast(0.05)
                        val speed = done / secs
                        val eta = if (total > done && speed > 1024) ((total - done) / speed).toInt() else -1
                        val extra = if (done <= 0) "" else if (eta >= 0) " · ${human(speed.toLong())}/s · 约剩 $eta 秒" else " · ${human(speed.toLong())}/s"
                        ui {
                            if (total > 0) pbCompress.progress = (done * 1000 / total).toInt().coerceIn(0, 1000)
                            tvCompressStatus.text = "正在压缩… $pct%$extra"
                        }
                    }
                }
                val json = Native.nativeCompress(inputs.toTypedArray(), outFile.absolutePath, fmt, strat, 0, pw, progress)
                val o = JSONObject(json)
                ui { pbCompress.progress = 1000; tvCompressStatus.text = "正在保存到所选位置…" }
                val os = contentResolver.openOutputStream(destUri) ?: throw IOException("无法写入所选位置")
                os.use { outs -> outFile.inputStream().use { ins -> ins.copyTo(outs, 1 shl 16) } }
                val raw = o.optLong("raw")
                val out = o.optLong("out")
                val secs = o.optLong("elapsed_ms") / 1000.0
                val ratio = if (raw > 0) (100.0 - out * 100.0 / raw) else 0.0
                val delta = if (ratio >= 0) "省 ${String.format(Locale.US, "%.1f", ratio)}%" else "增大 ${String.format(Locale.US, "%.1f", -ratio)}%"
                val codec = o.optString("codec", "")
                val enc = o.optBoolean("encrypted")
                val line = "完成 · ${o.optInt("files")} 个文件 · ${human(raw)} → ${human(out)} · $delta · ${String.format(Locale.US, "%.1f", secs)} 秒" +
                    (if (codec.isNotEmpty()) " · $codec" else "") + (if (enc) " · 已加密" else "")
                val stratLabel = listOf("均衡（FCM-Lite）", "极限（FCM）", "快一点（LZC）", "不压缩（store）").getOrElse(stratIdxSnap) { strat }
                val ratioStr = if (ratio >= 0) String.format(Locale.US, "%.1f%%", ratio) else String.format(Locale.US, "增大 %.1f%%", -ratio)
                val report = buildString {
                    append("输出文件：").append(outTitle).append("\n")
                    append("压缩方式：").append(stratLabel).append("\n")
                    append("文件数：").append(o.optInt("files")).append("\n")
                    append("原始大小：").append(human(raw)).append("\n")
                    append("压缩后：").append(human(out)).append("\n")
                    append("压缩率：").append(ratioStr).append("\n")
                    if (codec.isNotEmpty()) append("编码：").append(codec).append("\n")
                    append("加密：").append(if (enc) "是（XChaCha20-Poly1305 + Argon2id）" else "否").append("\n")
                    append("用时：").append(String.format(Locale.US, "%.1f", secs)).append(" 秒")
                }
                ui {
                    pbCompress.visibility = View.INVISIBLE
                    setBusy(false)
                    lastReport = report
                    tvCompressStatus.text = line
                    tvCompressStatus.setTextColor(C_GREEN)
                    toast("压缩完成")
                }
            } catch (t: Throwable) {
                ui {
                    pbCompress.visibility = View.INVISIBLE
                    setBusy(false)
                    val m = friendlyError(t.message ?: t.toString())
                    tvCompressStatus.setTextColor(C_RED)
                    tvCompressStatus.text = "压缩失败：$m"
                    showError("压缩失败", t.message ?: t.toString())
                }
            } finally {
                stage.deleteRecursively()
                outFile.delete()
            }
        }.start()
    }

    // ======================= browse / extract flow =======================

    private fun pickArchive() {
        if (busy) return
        val i = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "*/*"
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
        }
        startActivityForResult(i, REQ_OPEN_ARC)
    }

    private fun openArchiveUri(uri: Uri) {
        pendingRecentUri = uri
        setBusy(true)
        pbBrowse.visibility = View.VISIBLE
        tvBrowseStatus.setTextColor(C_MUTED)
        tvBrowseStatus.text = "正在读取压缩包…"
        val name = sanitize(displayName(uri))
        Thread {
            try {
                val dir = File(cacheDir, "arc").apply { mkdirs() }
                // one archive session at a time: drop old copies so cache/arc never grows, and a
                // failed open can never leave the old session pointing at a file overwritten by
                // the new one.
                dir.listFiles()?.forEach { it.delete() }
                val f = File(dir, name)
                copyUriToFile(uri, f)
                tryOpen(f, "")
            } catch (t: Throwable) {
                ui {
                    pbBrowse.visibility = View.INVISIBLE
                    resetArchiveState("打开失败：${friendlyError(t.message ?: t.toString())}")
                }
            }
        }.start()
    }

    /** Clear the archive session / list so a failed open never leaves stale entries behind. */
    private fun resetArchiveState(statusText: String) {
        entries.clear()
        arcFile = null
        arcPw = ""
        arcFormat = ""
        arcCwd = ""
        searchQuery = ""
        if (::etSearch.isInitialized) etSearch.setText("")
        try { Native.nativeClose() } catch (_: Throwable) {}
        rebuildBrowseList()
        tvBrowseStatus.setTextColor(C_MUTED)
        tvBrowseStatus.text = statusText
        pbBrowse.visibility = View.INVISIBLE
        cancelableWork = false
        setBusy(false)
    }

    private fun isPasswordError(msg: String): Boolean {
        val l = msg.lowercase()
        return l.contains("password") || l.contains("decrypt") || l.contains("密码") || l.contains("kdf")
    }

    private fun tryOpen(f: File, pw: String) {
        try {
            val json = Native.nativeOpen(f.absolutePath, pw)
            val o = JSONObject(json)
            val arr = o.getJSONArray("items")
            val list = ArrayList<ArcEntry>()
            for (i in 0 until arr.length()) {
                val it = arr.getJSONObject(i)
                val path = it.getString("path")
                val nm = path.trimEnd('/').substringAfterLast('/').ifEmpty { path }
                list.add(ArcEntry(path, nm, it.getBoolean("dir"), it.getLong("size"), it.optString("method")))
            }
            ui {
                entries.clear(); entries.addAll(list)
                arcFile = f; arcPw = pw; arcFormat = o.optString("format")
                arcCwd = ""
                searchQuery = ""
                if (::etSearch.isInitialized) etSearch.setText("")
                pendingRecentUri?.let { rememberRecent(f.name, it.toString()) }
                rebuildBrowseList()
                pbBrowse.visibility = View.INVISIBLE
                setBusy(false)
                tvBrowseStatus.setTextColor(C_MUTED)
                tvBrowseStatus.text = "点文件夹进入、点文件预览；长按可另存为；或点下方「解压全部到…」"
            }
        } catch (t: Throwable) {
            val msg = t.message ?: t.toString()
            if (isPasswordError(msg)) {
                ui {
                    pbBrowse.visibility = View.INVISIBLE
                    val l = msg.lowercase()
                    // AEAD cannot tell a wrong password from corrupted data: say so instead of
                    // looping on "密码错误" forever.
                    val hint = when {
                        l.contains("decrypt failed") -> "密码错误，或压缩包已损坏（请重试，或换一个完好的文件）"
                        l.contains("wrong") -> "密码错误，请重试"
                        else -> "这个压缩包已加密，请输入密码"
                    }
                    askPassword(hint) { p ->
                        ui { pbBrowse.visibility = View.VISIBLE; tvBrowseStatus.text = "正在解锁…" }
                        Thread { tryOpen(f, p) }.start()
                    }
                }
            } else {
                ui {
                    resetArchiveState("打不开：${friendlyError(msg)}")
                    showError("打不开这个压缩包", msg)
                }
            }
        }
    }

    private fun askPassword(hint: String, onOk: (String) -> Unit) {
        val box = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; setPadding(dp(20), dp(8), dp(20), 0) }
        box.addView(textView(hint, 13f, C_MUTED))
        val et = EditText(this).apply {
            this.hint = "密码"
            setSingleLine()
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
            transformationMethod = android.text.method.PasswordTransformationMethod.getInstance()
        }
        box.addView(et)
        AlertDialog.Builder(this)
            .setTitle("需要密码")
            .setView(box)
            .setPositiveButton("确定") { _, _ ->
                val pw = et.text.toString()
                if (pw.isEmpty()) {
                    setBusy(false)
                    tvBrowseStatus.setTextColor(C_MUTED)
                    tvBrowseStatus.text = "未输入密码"
                    toast("密码不能为空")
                } else onOk(pw)
            }
            .setNegativeButton("取消") { _, _ ->
                setBusy(false)
                tvBrowseStatus.text = "已取消输入密码"
            }
            .setCancelable(false)
            .show()
    }

    // ======================= preview =======================

    private fun looksLikeImage(b: ByteArray): Boolean {
        fun u(i: Int) = b[i].toInt() and 0xFF
        if (b.size >= 8 && u(0) == 0x89 && u(1) == 0x50 && u(2) == 0x4E && u(3) == 0x47) return true
        if (b.size >= 3 && u(0) == 0xFF && u(1) == 0xD8 && u(2) == 0xFF) return true
        if (b.size >= 6 && u(0) == 'G'.code && u(1) == 'I'.code && u(2) == 'F'.code && u(3) == '8'.code) return true
        if (b.size >= 26 && u(0) == 'B'.code && u(1) == 'M'.code && u(6) == 0 && u(7) == 0 && u(8) == 0 && u(9) == 0) {
            val dib = u(14) or (u(15) shl 8) or (u(16) shl 16) or (u(17) shl 24)
            if (dib == 12 || dib == 40 || dib == 52 || dib == 56 || dib == 108 || dib == 124) return true
        }
        if (b.size >= 12 && u(0) == 'R'.code && u(1) == 'I'.code && u(2) == 'F'.code && u(3) == 'F'.code &&
            u(8) == 'W'.code && u(9) == 'E'.code && u(10) == 'B'.code && u(11) == 'P'.code) return true
        return false
    }

    private fun isLikelyBinary(b: ByteArray): Boolean {
        val n = minOf(b.size, 4096)
        if (n == 0) return false
        var ctrl = 0
        for (i in 0 until n) {
            val c = b[i].toInt() and 0xFF
            if (c == 0) return true
            if (c < 0x09 || (c in 0x0E..0x1F)) ctrl++
        }
        return ctrl * 100 > n * 5
    }

    private fun decodeText(b: ByteArray): String {
        if (b.size >= 3 && (b[0].toInt() and 0xFF) == 0xEF && (b[1].toInt() and 0xFF) == 0xBB && (b[2].toInt() and 0xFF) == 0xBF)
            return String(b, 3, b.size - 3, Charsets.UTF_8)
        if (b.size >= 2 && (b[0].toInt() and 0xFF) == 0xFF && (b[1].toInt() and 0xFF) == 0xFE)
            return String(b, 2, b.size - 2, Charsets.UTF_16LE)
        if (b.size >= 2 && (b[0].toInt() and 0xFF) == 0xFE && (b[1].toInt() and 0xFF) == 0xFF)
            return String(b, 2, b.size - 2, Charsets.UTF_16BE)
        try {
            return Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(b)).toString()
        } catch (_: Exception) {}
        // cut in the middle of a UTF-8 sequence? drop up to 3 trailing bytes
        for (k in 1..3) {
            if (b.size > k) {
                try {
                    return Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(b, 0, b.size - k)).toString()
                } catch (_: Exception) {}
            }
        }
        return try { String(b, charset("GBK")) } catch (_: Exception) { String(b, Charsets.ISO_8859_1) }
    }

    private fun hexDump(b: ByteArray, max: Int): String {
        val n = minOf(b.size, max)
        val sb = StringBuilder(n / 16 * 80 + 16)
        var off = 0
        while (off < n) {
            val end = minOf(off + 16, n)
            sb.append(String.format("%08x  ", off))
            for (i in 0 until 16) {
                if (off + i < end) sb.append(String.format("%02x ", b[off + i].toInt() and 0xFF)) else sb.append("   ")
                if (i == 7) sb.append(' ')
            }
            sb.append(" |")
            for (i in off until end) {
                val c = b[i].toInt() and 0xFF
                sb.append(if (c in 0x20..0x7E) c.toChar() else '.')
            }
            sb.append("|\n")
            off = end
        }
        return sb.toString()
    }

    private fun u8(b: ByteArray, i: Int): Int = b[i].toInt() and 0xFF

    /** Decode an image safely on the calling (background) thread: reject absurd pixel counts,
     *  downsample large pictures and convert OOM into an IOException for the UI. */
    private fun decodeImageSafe(bytes: ByteArray): android.graphics.Bitmap? {
        try {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            val w = bounds.outWidth
            val h = bounds.outHeight
            if (w <= 0 || h <= 0) return null
            if (w.toLong() * h.toLong() > 40_000_000L) {
                throw IOException("图片分辨率过大（${w}×${h}），不加载预览（可解压后用相册查看）")
            }
            var sample = 1
            while (w / sample > 2048 || h / sample > 2048) sample *= 2
            val opts = BitmapFactory.Options().apply { inSampleSize = sample }
            return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)
        } catch (oom: OutOfMemoryError) {
            throw IOException("图片太大，内存不足，无法预览（可解压后用相册查看）")
        }
    }

    private fun previewEntry(e: ArcEntry) {
        if (busy) return
        setBusy(true)
        tvBrowseStatus.text = "正在解码 ${e.name} …"
        Thread {
            try {
                val head = Native.nativePreview(e.path, 4096) ?: throw IOException("没有读到内容")
                val img = looksLikeImage(head)
                val cap = if (img) minOf(e.size, 32L * 1024 * 1024).toInt() else 256 * 1024
                val bytes = if (e.size <= 4096) head else (Native.nativePreview(e.path, cap) ?: head)
                val truncated = bytes.size.toLong() < e.size
                if (img && !truncated) {
                    val bmp = decodeImageSafe(bytes)
                    if (bmp != null) {
                        ui { showImageDialog(e, bmp) }
                        return@Thread
                    }
                }
                val hasBom = bytes.size >= 2 &&
                    ((u8(bytes, 0) == 0xFF && u8(bytes, 1) == 0xFE) || (u8(bytes, 0) == 0xFE && u8(bytes, 1) == 0xFF)) ||
                    (bytes.size >= 3 && u8(bytes, 0) == 0xEF && u8(bytes, 1) == 0xBB && u8(bytes, 2) == 0xBF)
                val txt: String
                val mono: Boolean
                val note: String?
                if (img) {
                    val dumped = minOf(bytes.size, 1024)
                    txt = hexDump(bytes, 1024)
                    mono = true
                    note = "图片 ${e.name}（${human(e.size)}）未按图片显示；十六进制预览前 ${human(dumped.toLong())}"
                } else if (!hasBom && isLikelyBinary(bytes)) {
                    txt = hexDump(bytes, 4096)
                    mono = true
                    note = if (e.size > 4096) "二进制预览：前 4.0 KB / 共 ${human(e.size)}" else null
                } else {
                    txt = decodeText(bytes)
                    mono = false
                    note = if (truncated) "仅显示前 ${human(bytes.size.toLong())} / 共 ${human(e.size)}" else null
                }
                ui { showTextDialog(e, txt, mono, note) }
            } catch (t: Throwable) {
                ui { showError("预览失败", t.message ?: t.toString()) }
            } finally {
                ui {
                    setBusy(false)
                    if (tvBrowseStatus.text.startsWith("正在解码")) tvBrowseStatus.text = "点条目预览，或点下方「解压全部到…」"
                }
            }
        }.start()
    }

    private fun showTextDialog(e: ArcEntry, txt: String, mono: Boolean, note: String?) {
        val body = (if (note != null) "【$note】\n\n" else "") + (if (txt.isEmpty()) "（空文件）" else txt)
        val tv = TextView(this).apply {
            text = body
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setTextColor(C_FG)
            if (mono) {
                typeface = Typeface.MONOSPACE
                setHorizontallyScrolling(true)
            }
            setTextIsSelectable(true)
            setPadding(dp(16), dp(8), dp(16), dp(8))
            setLineSpacing(0f, 1.1f)
        }
        val sv = if (mono) {
            val hsv = HorizontalScrollView(this).apply { addView(tv) }
            ScrollView(this).apply { addView(hsv) }
        } else {
            ScrollView(this).apply { addView(tv) }
        }
        AlertDialog.Builder(this)
            .setTitle("${e.name}  (${human(e.size)})")
            .setView(sv)
            .setPositiveButton("关闭", null)
            .setNeutralButton("另存为…") { _, _ -> saveEntryAsDialog(e) }
            .show()
    }

    private fun showImageDialog(e: ArcEntry, bmp: android.graphics.Bitmap) {
        val box = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; gravity = Gravity.CENTER_HORIZONTAL }
        box.addView(textView("${bmp.width} × ${bmp.height}  ·  ${human(e.size)}", 12f, C_MUTED).apply {
            setPadding(0, dp(10), 0, dp(6))
        })
        val iv = ImageView(this).apply {
            setImageBitmap(bmp)
            adjustViewBounds = true
            scaleType = ImageView.ScaleType.FIT_CENTER
            setPadding(dp(8), 0, dp(8), dp(8))
        }
        box.addView(iv, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        AlertDialog.Builder(this)
            .setTitle(e.name)
            .setView(ScrollView(this).apply { addView(box) })
            .setPositiveButton("关闭", null)
            .setNeutralButton("另存为…") { _, _ -> saveEntryAsDialog(e) }
            .show()
    }

    // ======================= extract =======================

    private fun onExtractClicked() {
        if (busy) { toast("有任务正在进行中，请稍候…"); return }
        if (arcFile == null) { toast("先打开压缩包"); return }
        startActivityForResult(Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), REQ_TREE_OUT)
    }

    private fun onTestClicked() {
        if (busy) return
        val arc = arcFile ?: run { toast("先打开压缩包"); return }
        val pw = arcPw
        cancelableWork = true
        cancelRequested = false
        setBusy(true)
        pbBrowse.visibility = View.VISIBLE
        pbBrowse.progress = 0
        tvBrowseStatus.setTextColor(C_MUTED)
        tvBrowseStatus.text = "正在测试（解压到缓存并校验全部哈希）…"
        Thread {
            val outDir = File(cacheDir, "test_${System.currentTimeMillis()}")
            try {
                val prog = makeExtractProgress()
                val n = Native.nativeExtractProgress(arc.absolutePath, outDir.absolutePath, pw, prog)
                ui {
                    pbBrowse.visibility = View.INVISIBLE
                    cancelableWork = false
                    setBusy(false)
                    if (n < 0) {
                        tvBrowseStatus.setTextColor(C_MUTED)
                        tvBrowseStatus.text = "已取消测试"
                    } else {
                        tvBrowseStatus.setTextColor(C_GREEN)
                        tvBrowseStatus.text = "测试通过：$n 个文件（CRC32 + SHA-256 校验一致）"
                        AlertDialog.Builder(this)
                            .setTitle("测试通过")
                            .setMessage("全部 $n 个文件校验一致（CRC32 + SHA-256）。")
                            .setPositiveButton("好的", null)
                            .show()
                    }
                }
            } catch (t: Throwable) {
                ui {
                    pbBrowse.visibility = View.INVISIBLE
                    cancelableWork = false
                    setBusy(false)
                    if (cancelRequested || t is CancelledByUser) {
                        tvBrowseStatus.setTextColor(C_MUTED)
                        tvBrowseStatus.text = "已取消测试"
                    } else {
                        tvBrowseStatus.setTextColor(C_RED)
                        tvBrowseStatus.text = "测试失败：${friendlyError(t.message ?: t.toString())}"
                        showError("测试失败（压缩包可能已损坏）", t.message ?: t.toString())
                    }
                }
            } finally {
                outDir.deleteRecursively()
            }
        }.start()
    }

    /** Determinate progress listener for nativeExtractProgress (extract / test). */
    private fun makeExtractProgress(): Native.Progress {
        return object : Native.Progress {
            private var last = 0L
            override fun onProgress(done: Long, total: Long) {
                val now = System.currentTimeMillis()
                if (now - last < 80 && done < total) return
                last = now
                val pct = if (total > 0) (done * 100 / total).toInt().coerceIn(0, 100) else 0
                ui {
                    if (total > 0) pbBrowse.progress = (done * 1000 / total).toInt().coerceIn(0, 1000)
                    if (!tvBrowseStatus.text.startsWith("正在取消")) tvBrowseStatus.text = "正在解压… $pct%"
                }
            }
        }
    }

    private fun startExtract(treeUri: Uri) {
        val arc = arcFile ?: return
        val pw = arcPw
        cancelableWork = true
        cancelRequested = false
        setBusy(true)
        pbBrowse.visibility = View.VISIBLE
        pbBrowse.progress = 0
        tvBrowseStatus.setTextColor(C_MUTED)
        tvBrowseStatus.text = "正在解压…"
        Thread {
            val outDir = File(cacheDir, "ex_${System.currentTimeMillis()}")
            try {
                val n = Native.nativeExtractProgress(arc.absolutePath, outDir.absolutePath, pw, makeExtractProgress())
                if (n < 0 || cancelRequested) {
                    ui {
                        pbBrowse.visibility = View.INVISIBLE
                        cancelableWork = false
                        setBusy(false)
                        tvBrowseStatus.setTextColor(C_MUTED)
                        tvBrowseStatus.text = "已取消解压"
                        toast("已取消解压")
                    }
                    return@Thread
                }
                ui { tvBrowseStatus.text = "正在写入所选文件夹…（$n 个文件）" }
                val rootDoc = DocumentsContract.getTreeDocumentId(treeUri)
                val rootUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootDoc)
                val written = copyNodeToTree(outDir, rootUri)
                ui {
                    pbBrowse.visibility = View.INVISIBLE
                    cancelableWork = false
                    setBusy(false)
                    tvBrowseStatus.setTextColor(C_GREEN)
                    if (written > 0) {
                        tvBrowseStatus.text = "已解压 $written 个文件到所选文件夹"
                        AlertDialog.Builder(this)
                            .setTitle("解压完成")
                            .setMessage("共解压 $written 个文件到所选文件夹。")
                            .setPositiveButton("好的", null)
                            .show()
                    } else {
                        tvBrowseStatus.text = "压缩包内没有文件（空目录结构已创建，如有）"
                        AlertDialog.Builder(this)
                            .setTitle("解压完成")
                            .setMessage("没有文件可写出；如归档含空文件夹，其目录结构已创建。")
                            .setPositiveButton("好的", null)
                            .show()
                    }
                }
            } catch (t: Throwable) {
                ui {
                    pbBrowse.visibility = View.INVISIBLE
                    cancelableWork = false
                    setBusy(false)
                    if (cancelRequested || t is CancelledByUser) {
                        tvBrowseStatus.setTextColor(C_MUTED)
                        tvBrowseStatus.text = "已取消解压（已写入的部分文件保留在目标文件夹）"
                        toast("已取消解压")
                    } else {
                        tvBrowseStatus.setTextColor(C_RED)
                        tvBrowseStatus.text = "解压失败：${friendlyError(t.message ?: t.toString())}"
                        showError("解压失败", t.message ?: t.toString())
                    }
                }
            } finally {
                outDir.deleteRecursively()
            }
        }.start()
    }

    // ---------- save a single entry ----------

    private fun saveEntryAsDialog(e: ArcEntry) {
        if (busy) return
        if (e.size > 64L * 1024 * 1024) { toast("条目过大（超过 64 MB），请用「解压全部到…」"); return }
        pendingSaveEntry = e
        val i = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "application/octet-stream"
            putExtra(Intent.EXTRA_TITLE, sanitize(e.name))
            putExtra(
                "android.provider.extra.INITIAL_URI",
                Uri.parse("content://com.android.externalstorage.documents/document/primary%3ADownload"),
            )
        }
        startActivityForResult(i, REQ_SAVE_ENTRY)
    }

    private fun startSaveEntry(e: ArcEntry, destUri: Uri) {
        if (busy) return
        setBusy(true)
        tvBrowseStatus.setTextColor(C_MUTED)
        tvBrowseStatus.text = "正在提取 ${e.name} …"
        Thread {
            try {
                val cap = minOf(e.size, Int.MAX_VALUE.toLong()).toInt()
                val bytes = Native.nativePreview(e.path, cap) ?: throw IOException("没有读到内容")
                if (bytes.size.toLong() < e.size) throw IOException("提取不完整（${bytes.size} / ${e.size} 字节）")
                val os = contentResolver.openOutputStream(destUri) ?: throw IOException("无法写入所选位置")
                os.use { it.write(bytes) }
                ui {
                    setBusy(false)
                    tvBrowseStatus.setTextColor(C_GREEN)
                    tvBrowseStatus.text = "已另存为：${e.name}（${human(bytes.size.toLong())}）"
                    toast("已另存为：${e.name}")
                }
            } catch (t: Throwable) {
                ui {
                    setBusy(false)
                    tvBrowseStatus.setTextColor(C_RED)
                    tvBrowseStatus.text = "另存失败：${friendlyError(t.message ?: t.toString())}"
                    showError("另存失败", t.message ?: t.toString())
                }
            }
        }.start()
    }

    private fun copyNodeToTree(file: File, parentDocUri: Uri): Int {
        var count = 0
        val resolver = contentResolver
        val children = file.listFiles() ?: return 0
        for (f in children) {
            if (cancelRequested) throw CancelledByUser()
            if (f.isDirectory) {
                val dirUri = DocumentsContract.createDocument(resolver, parentDocUri, DocumentsContract.Document.MIME_TYPE_DIR, f.name)
                    ?: throw IOException("无法创建文件夹：${f.name}")
                count += copyNodeToTree(f, dirUri)
            } else {
                val docUri = DocumentsContract.createDocument(resolver, parentDocUri, "application/octet-stream", f.name)
                    ?: throw IOException("无法创建文件：${f.name}")
                val os = resolver.openOutputStream(docUri) ?: throw IOException("无法写入：${f.name}")
                os.use { outs -> f.inputStream().use { ins -> ins.copyTo(outs, 1 shl 16) } }
                count++
            }
        }
        return count
    }

    // ======================= activity results =======================

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        if (busy) { toast("有任务正在进行中，请稍候…"); return }
        if (::pageBrowse.isInitialized && pageBrowse.visibility == View.VISIBLE) {
            if (searchQuery.isNotEmpty()) {
                searchQuery = ""
                etSearch.setText("")
                return
            }
            if (arcCwd.isNotEmpty()) {
                browseUp()
                return
            }
        }
        @Suppress("DEPRECATION")
        super.onBackPressed()
    }

    @Deprecated("Activity result API is fine here; no AndroidX dependency on purpose")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (resultCode != RESULT_OK) {
            if (requestCode == REQ_CREATE) {
                tvCompressStatus.setTextColor(C_MUTED)
                tvCompressStatus.text = "已取消压缩"
                toast("已取消压缩")
            }
            if (requestCode == REQ_TREE_OUT) {
                tvBrowseStatus.setTextColor(C_MUTED)
                tvBrowseStatus.text = "已取消解压"
                toast("已取消解压")
            }
            if (requestCode == REQ_SAVE_ENTRY) {
                pendingSaveEntry = null
                tvBrowseStatus.setTextColor(C_MUTED)
                tvBrowseStatus.text = "已取消另存"
            }
            return
        }
        when (requestCode) {
            REQ_FILES -> {
                val uris = ArrayList<Uri>()
                val clip = data?.clipData
                if (clip != null) {
                    for (i in 0 until clip.itemCount) clip.getItemAt(i).uri?.let { uris.add(it) }
                } else {
                    data?.data?.let { uris.add(it) }
                }
                for (u in uris) {
                    if (picked.none { it.uri == u }) picked.add(PickedItem(u, displayName(u), false))
                }
                refreshPicked()
            }
            REQ_TREE_IN -> {
                val u = data?.data ?: return
                // tree doc id looks like "primary:Download/fucktest/docs": take only "docs"
                val nm = DocumentsContract.getTreeDocumentId(u).substringAfterLast(':').substringAfterLast('/').ifEmpty { "文件夹" }
                if (picked.none { it.uri == u }) picked.add(PickedItem(u, nm, true))
                refreshPicked()
            }
            REQ_CREATE -> {
                val u = data?.data ?: return
                startCompress(u)
            }
            REQ_OPEN_ARC -> {
                val u = data?.data ?: return
                try {
                    contentResolver.takePersistableUriPermission(u, Intent.FLAG_GRANT_READ_URI_PERMISSION)
                } catch (_: Throwable) {}
                openArchiveUri(u)
            }
            REQ_TREE_OUT -> {
                val u = data?.data ?: return
                startExtract(u)
            }
            REQ_SAVE_ENTRY -> {
                val u = data?.data ?: return
                val e = pendingSaveEntry
                pendingSaveEntry = null
                if (e != null) startSaveEntry(e, u)
            }
        }
    }

    // ======================= list adapter =======================

    private inner class EntryAdapter : BaseAdapter() {
        private inner class Holder(val badge: TextView, val name: TextView, val sub: TextView, val sizeTv: TextView)
        override fun getCount(): Int = shown.size
        override fun getItem(position: Int): Any = shown[position]
        override fun getItemId(position: Int): Long = position.toLong()

        override fun getView(position: Int, convertView: View?, parent: ViewGroup?): View {
            val rootV: LinearLayout
            val h: Holder
            if (convertView is LinearLayout && convertView.tag is Holder) {
                rootV = convertView
                h = convertView.tag as Holder
            } else {
                val row = LinearLayout(this@MainActivity).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER_VERTICAL
                    setPadding(dp(12), dp(9), dp(12), dp(9))
                }
                val badge = TextView(this@MainActivity).apply {
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                    setTextColor(Color.WHITE)
                    setTypeface(typeface, Typeface.BOLD)
                    gravity = Gravity.CENTER
                }
                row.addView(badge, LinearLayout.LayoutParams(dp(30), dp(30)))
                val nameCol = LinearLayout(this@MainActivity).apply { orientation = LinearLayout.VERTICAL; setPadding(dp(10), 0, dp(8), 0) }
                val name = TextView(this@MainActivity).apply {
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
                    setTextColor(C_FG)
                    maxLines = 1
                    ellipsize = android.text.TextUtils.TruncateAt.MIDDLE
                }
                val sub = TextView(this@MainActivity).apply {
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 11.5f)
                    setTextColor(C_DIM)
                    maxLines = 1
                    ellipsize = android.text.TextUtils.TruncateAt.MIDDLE
                }
                nameCol.addView(name)
                nameCol.addView(sub)
                row.addView(nameCol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
                val sizeTv = TextView(this@MainActivity).apply {
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                    setTextColor(C_MUTED)
                }
                row.addView(sizeTv)
                h = Holder(badge, name, sub, sizeTv)
                row.tag = h
                rootV = row
            }
            val e = shown.getOrNull(position) ?: return rootV
            if (e.isUp) {
                h.badge.text = "↑"
                h.badge.background = rounded(Color.parseColor("#7B8A99"), 6)
                h.name.text = e.name
                h.sub.text = "返回上一级"
                h.sizeTv.text = ""
                return rootV
            }
            val ext = entryExt(e)
            val isImgExt = ext in listOf("png", "jpg", "jpeg", "gif", "bmp", "webp")
            val isTxtExt = ext in listOf("txt", "md", "json", "xml", "log", "csv", "html", "js", "css", "py", "rs", "kt", "java", "c", "h", "cpp", "go", "sh", "ini", "cfg", "conf", "yml", "yaml", "toml")
            val (code, col) = when {
                e.dir -> "夹" to C_AMBER
                isImgExt -> "图" to C_GREEN
                isTxtExt -> "文" to C_BLUE
                else -> "二" to Color.parseColor("#7B8A99")
            }
            h.badge.text = code
            h.badge.background = rounded(col, 6)
            h.name.text = e.name
            if (searchQuery.trim().isNotEmpty()) {
                h.sub.text = if (e.dir) "文件夹 · /${e.path.trimEnd('/')}" else "/" + (e.path.substringBeforeLast('/', "").ifEmpty { "" })
            } else {
                h.sub.text = if (e.dir) "文件夹" else "根目录"
            }
            h.sizeTv.text = if (e.dir) "" else human(e.size)
            return rootV
        }
    }

    companion object {
        private const val REQ_FILES = 101
        private const val REQ_TREE_IN = 102
        private const val REQ_CREATE = 103
        private const val REQ_OPEN_ARC = 104
        private const val REQ_TREE_OUT = 105
        private const val REQ_SAVE_ENTRY = 106
    }
}
