# TestFlight

How the iPhone app goes to testers, for the owner of the Apple Developer account. The app record, the certificates,
the upload and the testers are yours to make. What App Review is told for
the App Store itself is in `REVIEW.md`; this page builds on it.

**Desktop version a tester needs:** Wisp Study ________ or later (the first release with 设置 › 手机 and 本机网络).
Fill this in before sending the texts below; it appears in both of them as `<桌面版本>` / `<desktop version>`.

**Before inviting anyone but yourself:** as of this writing a released desktop build does not show 设置 › 手机 at
all. The page is listed only when `remote::RELAY` names a real relay or `WISP_STUDY_PHONE` is set in the
environment (`docs/dev/mobile.md`, "When the page is offered"). The texts below assume a tester finds the page, so
the version filled in above must be one that shows it: either a relay at a real `https` address in `RELAY`, or the
page opened for 本机网络 alone (a change on the desktop's side, not made here). Until then, only testers who start
the desktop app with `WISP_STUDY_PHONE=1` can pair; the demo works for everyone.

## The owner's steps, in order

1. **The team.** A paid Apple Developer Program membership. Its Team ID (ten letters and digits) is under
   developer.apple.com › Account › Membership details.
2. **The bundle ID.** developer.apple.com › Certificates, Identifiers & Profiles › Identifiers › +: an App ID,
   explicit, `com.wisp.study.ios`. No capabilities are needed (no push, no iCloud, no App Groups).
3. **The app record.** App Store Connect › Apps › + › New App: platform iOS, name Wisp Study (if the name is taken,
   one beside it; the name under the icon stays "Wisp Study"), primary language Simplified Chinese, bundle ID
   `com.wisp.study.ios`, a SKU of your choosing (`wisp-study-ios`), full access.
4. **Xcode signed in.** Xcode › Settings › Accounts, with an Apple ID of the team. The script signs through it.
5. **A build, exported but not sent**, to see that signing works:

   ```sh
   WISP_IOS_TEAM=<Team ID> ios/scripts/archive.sh 1
   ```

   It makes the Xcode project, runs the unit tests on a simulator (CI does not run them; when one fails nothing is
   archived, and `--skip-tests` archives without them), archives Release with build number 1 and exports an `.ipa`
   for App Store Connect into `ios/build/release/0.1.0-1/export/`. Xcode may create an Apple Distribution certificate and an App Store profile for
   `com.wisp.study.ios` in the team if there are none (`-allowProvisioningUpdates`); that is the only thing it makes
   in the account.
6. **The upload:**

   ```sh
   WISP_IOS_TEAM=<Team ID> ios/scripts/archive.sh 1 --upload
   ```

   Before it sends anything it says what (version, build, bundle, team, file and size) and where (App Store Connect),
   and in a terminal asks you to type `yes`. Each later upload needs a higher build number (`2`, `3`, …); the version
   testers see is `MARKETING_VERSION` in `ios/project.yml` (now 0.1.0). The build shows under TestFlight once Apple
   has processed it, usually in some minutes.
7. **Export compliance.** Answered by the build itself (`ITSAppUsesNonExemptEncryption` is NO, the reasoning in
   `project.yml` and `REVIEW.md`), so App Store Connect asks nothing per build.
8. **Test information** (TestFlight › Test Information): a feedback email, the beta description and "What to Test"
   below, and the Beta App Review information: a contact, "sign-in required" left off, and the notes below.
9. **Testers.**
   - **Internal testers** are people with a role in your App Store Connect team (up to 100). Add them to an internal
     group; every processed build reaches them at once, with **no review**. Start here.
   - **External testers** are anyone else, by email or a public link (up to 10,000). The **first build of each
     version** goes through **Beta App Review** before they get it (usually a day or so); later builds of the same
     version normally go out without another review. Use them once the internal round looks right.
   - A build can be tested for 90 days after upload.

The App Store listing in mainland China needs an ICP filing (`REVIEW.md`); whether it touches TestFlight testers there
is yours to check.

## Where it stands

- **Builds 1 to 16 of 0.1.0 are taken.** Build 1 was uploaded on 2026-12-08 (app record 6844782211, signed with a
  cloud-managed Apple Distribution certificate and the profile "iOS Team Store Provisioning Profile:
  com.wisp.study.ios"). Build 3 was uploaded from elsewhere; App Store Connect then refused build 2 ("The bundle
  version must be higher than the previously uploaded version"), so a number left out below the highest is lost.
  Build 4, uploaded by the script on 2026-12-09, is the first that runs on an iPad (the large-screen panes,
  `docs/dev/mobile.md`); build 5 went up later that day from another checkout, and a build 7 was archived in another.
  Build 8, uploaded by the script on 2026-12-09 from the branch of PR 677, is the first with 播客 (podcasts made on the
  computer, heard while they come) and a podcast in the demo. Build 9, uploaded by the script on 2026-12-10 from `main` at the merge of PR 694, is the first with 添加文献 and 生成播客 from
  the phone, the PDF reader (目录, 找字, the page left at, selection), the offline shelf, Mermaid drawn on the phone and
  paper titles in Spotlight. Build 10, uploaded on 2026-12-10 from `main` at the merge of PR 700, is the first with the
  share extension and the 待发箱 (and the reader of PRs 698 and 699). Build 11, uploaded by the script on 2026-12-11
  from the branch of the PR that added it, is the first with 筛选 on the phone (it needs a desktop newer than 0.35.0).
  Build 12, uploaded on 2026-12-11 from `main`, adds 整篇收进来 and a tag to what is added (PR 736), with the
  answer an outbox item keeps holding them. Build 13 went up from another checkout. Build 14, uploaded by the script on
  2026-12-15 from `main` at the merge of PR 813, goes with desktop 0.40.0: it names the paper of `get_paper` `paperId`
  (PR 810), which a computer older than 0.40.0 refuses. Build 15 went up from
  elsewhere and was not noted here (App Store Connect refused this number on 2026-12-23). Build 16, uploaded by the
  script on 2026-12-23 from the branch of PR 862, is the first that reads EPUBs; they need the desktop release after
  0.42.0 (`read_book`), and with an older one the phone says to update the computer. The next upload of 0.1.0 is build **17**: `WISP_IOS_TEAM=<Team ID> ios/scripts/archive.sh 17 --upload`. Ask App Store Connect (TestFlight › Builds) for the
  highest number before choosing one: an upload from another Mac or checkout does not show here.
- **The App Group** `group.com.wisp.study.ios`, which the app and its share extension `WispStudyShare` share
  (待发箱, `docs/dev/mobile.md`), was made by hand on 2026-12-10 on developer.apple.com and ticked on the App IDs
  `com.wisp.study.ios` and `com.wisp.study.ios.share`; `-allowProvisioningUpdates` registers an App ID but never a group.
  Profiles Xcode had made before that keep their old entitlements and fail the archive (「doesn't match the entitlements
  file's value for the com.apple.security.application-groups entitlement」): moved out of
  `~/Library/Developer/Xcode/UserData/Provisioning Profiles`, they were made again with the group. That day Apple's
  services dropped the connection (-1005) on four exports in a row; the signed archive was then uploaded alone, by the
  script's last step (`xcodebuild -exportArchive … upload.plist`), at the first try.
- That upload was done by hand, not by the script: the script of that day said "uploaded" when it had sent nothing.
  The export writes its own `ExportOptions.plist` into its export path, over the one the script had written there,
  and the script's `sed` from `export` to `upload` then matched nothing. Now the script keeps its options in
  `options/` apart from what an export writes, sets the upload's destination with PlistBuddy (which fails if the key
  is not there) and reads it back, and ends in an error unless `xcodebuild` itself said "Upload succeeded".
- During the first export Apple's services were out of reach for about a minute (error -1005 from
  `developerservices2.apple.com`). The script now keeps each step's output in `logs/` and says which it was: Apple's
  services not reached (run it again later; nothing in the signing is wrong) or a certificate, profile or account
  missing (steps 1 to 4).

## What to Test

Paste one into TestFlight's "What to Test" (it takes one text per language of the app's localizations).

**简体中文**

> Wisp Study 手机版是电脑上 Wisp Study 文献库的一扇窗：查一篇文献、读它的 PDF、翻以前的对话，或者向电脑上的助手提问。文献、全文、助手和模型密钥都留在电脑上，手机和电脑之间的内容经过加密。
>
> 需要：你自己电脑上的 Wisp Study <桌面版本> 或更新版本（macOS 或 Windows）。在电脑上打开「设置 › 手机」，打开「手机连接」；在家里用、不想经过任何服务器，就再打开「本机网络」，手机和电脑连同一个 Wi-Fi。
>
> 配对：电脑上点「配对新手机」，手机上点「扫码配对」扫二维码（或在电脑上复制配对链接，手机上点「粘贴配对链接」）。第一次连接时手机会问是否允许访问本地网络，请选「允许」。
>
> 没有电脑也能试：首页点「看看演示」，示例文献库、PDF 和会回答几个问题的助手都在里面，不需要网络。
>
> 请试试：打开文献库和文献，读 PDF，点回答里的引用看它是否翻到那一页、标出那句话，向助手提问；离开 Wi-Fi 再回来，看连接是否自己恢复。

**English**

> Wisp Study for iPhone is a window onto the Wisp Study library on your computer: look a paper up, read its PDF, go
> back over earlier conversations, or ask the computer's assistant. The papers, full texts, assistant and model keys
> stay on the computer; what passes between the phone and the computer is encrypted.
>
> You need Wisp Study <desktop version> or later on a computer of your own (macOS or Windows). On the computer, open
> Settings › Phone and turn on Phone connection. To use it at home without any server, also turn on Local network
> and keep the phone on the same Wi-Fi.
>
> To pair: on the computer choose Pair a new phone; on the phone tap Scan to Pair and scan the code (or copy the
> pairing link on the computer and tap Paste a Pairing Link on the phone). The first time it connects, the phone asks
> whether it may use the local network: choose Allow.
>
> Without a computer: tap Try the Demo on the first screen. A sample library, a PDF and an assistant that answers a
> few questions are all there, with no network needed.
>
> Please try: opening libraries and papers, reading PDFs, tapping a citation in an answer (does it open the page with
> the sentence marked?), asking the assistant, and leaving Wi-Fi and coming back (does the connection return by
> itself?).

## What a tester is asked to report

Put this at the end of the feedback email, or send it to testers with the invitation:

> 反馈时请写上：手机型号和 iOS 版本（设置 › 通用 › 关于本机），电脑上 Wisp Study 的版本，用的是「本机网络」还是中转服务器。最有用的是：哪个画面看起来不对（截图最好，TestFlight 里截屏后可以直接发送反馈）；连接断了以后没有自己恢复（当时在做什么、断了多久、离开或换了哪个网络）；引用没有翻到对的地方。
>
> When you report, please say: the phone model and iOS version (Settings › General › About), the Wisp Study version
> on the computer, and whether you used Local network or a relay. Most useful: a screen that looked wrong (a
> screenshot is best: take one in the app and TestFlight offers to send it as feedback); a connection that did not
> come back by itself (what you were doing, for how long it was gone, which network you left or joined); a citation
> that did not open at the right place.

## Beta App Review notes

For TestFlight › Test Information › Beta App Review Information › Notes. No sign-in is needed, so leave the demo
account empty.

**English**

> Wisp Study for iPhone is a companion to Wisp Study, a free desktop app (macOS and Windows) for keeping a library of
> research papers. The phone shows the libraries kept on the person's own computer: their papers, the papers' PDFs
> and earlier conversations with the desktop's assistant, and it can send a question to that assistant. Nothing is
> kept on any server of ours: the phone and the computer exchange end-to-end encrypted messages, either directly on
> the local network or through a relay that cannot read them.
>
> No account and no sign-in. To see every screen without a computer, tap **看看演示 / Try the Demo** on the first
> screen. The demo holds a sample library and a sample article, and an assistant that answers a few questions
> (offered as buttons on its screen) with the tool steps, a table, a formula and citations that open the PDF at the
> cited page. It works without a network connection. **离开 / Leave** in the banner at the top returns to the first
> screen.
>
> Pairing with a computer (扫码配对 / Scan to Pair) needs the desktop app, which shows a QR code under Settings ›
> Phone › Pair a New Phone. The camera can also scan handwritten signatures. Once paired, the app may ask for local network
> access: on the same Wi-Fi as the computer it reaches the computer directly.

**简体中文**

> Wisp Study 手机版是 Wisp Study 的配套应用；Wisp Study 是一个免费的桌面应用（macOS 和 Windows），用来管理科研文献库。手机上看到的是用户自己电脑上的文献库：文献、文献的 PDF、以前和桌面助手的对话，也可以向那个助手提问。我们的服务器上不保存任何内容：手机和电脑之间交换端到端加密的消息，要么在本地网络里直接连接，要么经过一个读不到内容的中转服务器。
>
> 不需要账号，也不需要登录。没有电脑也能看到每个画面：在首页点「看看演示 / Try the Demo」。演示里有一个示例文献库和一篇示例文章，还有一个会回答几个问题（画面上以按钮列出）的助手，回答里有工具步骤、表格、公式，以及点开后翻到 PDF 对应页的引用。演示不需要网络。顶部横幅里的「离开 / Leave」回到首页。
>
> 和电脑配对（扫码配对 / Scan to Pair）需要桌面应用，二维码在桌面应用的「设置 › 手机 › 配对新手机」里。相机还可以扫描手写签名。配对后应用可能会请求访问本地网络：和电脑在同一个 Wi-Fi 时，它直接连到电脑。

## What was checked before this page was written

On the simulator only, with no Apple team: an unsigned Release archive (`scripts/archive.sh <build> --unsigned`),
the Release build's demo with no network connection made, a pairing against `remote_desk --near`, and the demo on an
iPad. The script's signed and upload paths were run by its author only against a stand-in for `xcodebuild` that
writes its own `ExportOptions.plist` the way the real one does: the upload's options said `upload`, an upload that
did not say "Upload succeeded" ended in an error, and a -1005 and a missing profile each gave their own sentence. The
owner's real run of 2026-12-08 is under "Where it stands".
