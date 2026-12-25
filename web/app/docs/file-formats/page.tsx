import DocPage from "../../../components/DocPage";
import formats from "../../../file-formats.json";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/file-formats",
  "Supported File Formats for Attachments | Noyce",
  "Every kind of file you can attach to a coding agent or open in Noyce, and what the agent gets from it. All of it is read on your computer."
);

const groups = [...new Set(formats.map((it) => it.group))];

export default function Page() {
  return (
    <DocPage
      path="/docs/file-formats" updated="2026-12-25"
      published="2026-12-25"
      title="Supported file formats"
      answer="You can attach these files to a message or open them from a project. Noyce reads them on your own computer and gives every agent their contents, also when the agent cannot open the format itself."
    >
      {groups.map((group) => (
        <section key={group}>
          <h2>{group}</h2>
          <table>
            <thead><tr><th scope="col">Format</th><th scope="col">Files</th><th scope="col">What you and the agent get</th></tr></thead>
            <tbody>
              {formats.filter((it) => it.group === group).map((it) => (
                <tr key={it.name}><td>{it.name}</td><td>{it.extensions.map((extension) => `.${extension}`).join(", ")}</td><td>{it.reads}</td></tr>
              ))}
            </tbody>
          </table>
        </section>
      ))}
      <section>
        <h2>{"Limits"}</h2>
        <ul>
          <li>{"An attachment can be up to 15 MiB. A project file can be larger: documents up to 50 MiB, and databases, Parquet files and logs of any size, because Noyce reads only a part of those."}</li>
          <li>{"Of a table Noyce shows the first 200 rows and says how many there are. A long document or output is cut with a note that says so."}</li>
          <li>{"A file with a password, or a damaged one, gives a message that says what to do. Nothing in a file is run, and no address in it is opened."}</li>
          <li>{"What looks like a password or key is left out of the text for the agent."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Video and sound files"}</h2>
        <p>Noyce reads these with ffmpeg, which you install once. What is said comes from subtitles, or from whisper.cpp when you have it with a model. <a href="/docs/composer">The message box</a> has the commands for each system and the limits.</p>
      </section>
      <section>
        <h2>{"HEIC, HEIF and AVIF pictures"}</h2>
        <p>{"These need the system or a tool to open them. macOS opens them itself. Windows needs HEIF Image Extensions and HEVC Video Extensions (for AVIF, AV1 Video Extension) from the Microsoft Store. On Linux, install the package that has heif-convert, such as libheif-examples, or ImageMagick. Without one, Noyce says so and keeps the file for the agent."}</p>
      </section>
      <section>
        <h2>{"Scans and words in pictures"}</h2>
        <p>{"Noyce reads the words in scanned PDF pages, and in a picture when you open it in a pane and select Text, with the text recognition your computer has. Nothing is sent anywhere. The result can contain mistakes, and Noyce says so. Windows and macOS bring this; on Windows it knows the languages in your language settings. On Linux, install Tesseract with the languages you need, such as tesseract-ocr and tesseract-ocr-deu. Up to 20 pages of a PDF are read this way. Pages packed as JPEG 2000 or JBIG2 are not; print such a file to a new PDF first."}</p>
      </section>
      <section>
        <h2>{"Files of any other kind"}</h2>
        <p>{"You can attach any file. Noyce shows its type, size and SHA-256, and the agent gets the file itself to use its own tools on."}</p>
      </section>
      <section>
        <h2>{"Related guides"}</h2>
        <p><a href="/docs/composer">The message box</a> · <a href="/docs/editor-and-diff">Editor and diff</a> · <a href="/docs/privacy">Privacy</a></p>
      </section>
    </DocPage>
  );
}
