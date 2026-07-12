# Setting Nextcloud Live Photo Metadata

How to take live photo pairs (detected by `gphotos-takeout-tool --live-photo-json`)
and set the `files-live-photo` metadata in Nextcloud so the server treats them as a
single asset.

## Background

Nextcloud's live photo support uses a `files-live-photo` metadata key that stores the
*numeric file ID* of the paired file. **Both files must have the metadata** — each
one points to the other. For example, if `IMG_0001.HEIC` is file ID 42 and
`IMG_0001.MOV` is file ID 43:

- `IMG_0001.HEIC` gets `files-live-photo = "43"`
- `IMG_0001.MOV` gets `files-live-photo = "42"`

This bidirectional linking is necessary because:
- The `SyncLivePhotosListener` looks up the peer from whichever file triggers the
  event (rename, delete, copy). If only one side has the metadata, operating on the
  other side silently breaks the pair.
- The MOV video part is marked `hidden` in the WebDAV UI only when it has the
  `files-live-photo` metadata set.
- Direct deletion of the MOV is blocked only when the MOV itself has the metadata,
  preventing accidental unpairing.

Once set, `SyncLivePhotosListener` keeps them in sync through rename, copy, delete,
and trashbin operations.

`occ files:scan` does **not** detect or set this metadata — the pairing must be
established by the client or an external script.

---

## Option A: WebDAV PROPPATCH (curl)

The same mechanism the Nextcloud desktop/mobile clients use. Requires knowing the
file ID of each peer after upload.

### Step-by-step

#### 1. Upload both files

```bash
curl -u username:password -T IMG_0001.HEIC \
  "https://your-nextcloud/remote.php/dav/files/username/Photos/IMG_0001.HEIC"

curl -u username:password -T IMG_0001.MOV \
  "https://your-nextcloud/remote.php/dav/files/username/Photos/IMG_0001.MOV"
```

#### 2. Get the file IDs via PROPFIND

```bash
curl -u username:password -X PROPFIND \
  "https://your-nextcloud/remote.php/dav/files/username/Photos/IMG_0001.HEIC" \
  -H "Content-Type: application/xml" \
  -d '<?xml version="1.0"?>
<d:propfind xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">
  <d:prop>
    <oc:fileid/>
  </d:prop>
</d:propfind>'
```

Returns the file ID in `<oc:fileid>42</oc:fileid>`.

#### 3. Set `files-live-photo` metadata on each file

```bash
# On the HEIC: point to the MOV's file ID (43)
curl -u username:password -X PROPPATCH \
  "https://your-nextcloud/remote.php/dav/files/username/Photos/IMG_0001.HEIC" \
  -H "Content-Type: application/xml" \
  -d '<?xml version="1.0"?>
<d:propertyupdate xmlns:d="DAV:" xmlns:nc="http://nextcloud.org/ns">
  <d:set>
    <d:prop>
      <nc:metadata-files-live-photo>43</nc:metadata-files-live-photo>
    </d:prop>
  </d:set>
</d:propertyupdate>'

# On the MOV: point to the HEIC's file ID (42)
curl -u username:password -X PROPPATCH \
  "https://your-nextcloud/remote.php/dav/files/username/Photos/IMG_0001.MOV" \
  -H "Content-Type: application/xml" \
  -d '<?xml version="1.0"?>
<d:propertyupdate xmlns:d="DAV:" xmlns:nc="http://nextcloud.org/ns">
  <d:set>
    <d:prop>
      <nc:metadata-files-live-photo>42</nc:metadata-files-live-photo>
    </d:prop>
  </d:set>
</d:propertyupdate>'
```

### Automation pattern

Read the `--live-photo-json` output, upload each pair, resolve file IDs, PROPPATCH:

```python
import json, subprocess, re, os

with open("live_photos.json") as f:
    data = json.load(f)

for pair in data["live_photos"]:
    still = pair["still"]
    video = pair["video"]

    still_name = os.path.basename(still)
    video_name = os.path.basename(video)

    # Upload both files
    subprocess.run([
        "curl", "-u", "user:pass", "-T", still,
        f"https://nc.example.com/remote.php/dav/files/user/Photos/{still_name}"
    ])
    subprocess.run([
        "curl", "-u", "user:pass", "-T", video,
        f"https://nc.example.com/remote.php/dav/files/user/Photos/{video_name}"
    ])

    # Get file IDs
    still_id = get_file_id(still_name)   # PROPFIND + parse oc:fileid
    video_id = get_file_id(video_name)

    # Cross-link
    set_live_photo_metadata(still_name, video_id)   # HEIC points to MOV
    set_live_photo_metadata(video_name, still_id)   # MOV points to HEIC
```

---

## Option B: Custom `occ` Command (PHP)

Add a `metadata:set` command to Nextcloud core so you can set metadata from the CLI
without HTTP round-trips.

### Command skeleton

Create `core/Command/FilesMetadata/Set.php`:

```php
<?php
declare(strict_types=1);

namespace OC\Core\Command\FilesMetadata;

use OC\Core\Command\Base;
use OCP\Files\IRootFolder;
use OCP\FilesMetadata\IFilesMetadataManager;
use OCP\FilesMetadata\Model\IFilesMetadata;
use Symfony\Component\Console\Input\InputArgument;
use Symfony\Component\Console\Input\InputInterface;
use Symfony\Component\Console\Output\OutputInterface;

class Set extends Base {
    public function __construct(
        private IRootFolder $rootFolder,
        private IFilesMetadataManager $filesMetadataManager,
    ) {
        parent::__construct();
    }

    protected function configure(): void {
        $this
            ->setName('metadata:set')
            ->setDescription('Set a metadata value on a file')
            ->addArgument('fileId', InputArgument::REQUIRED, 'File ID')
            ->addArgument('key', InputArgument::REQUIRED, 'Metadata key (e.g. files-live-photo)')
            ->addArgument('value', InputArgument::REQUIRED, 'Metadata value')
            ->addOption('type', null, InputArgument::OPTIONAL, 'Value type: string, int, float, bool', 'string');
    }

    protected function execute(InputInterface $input, OutputInterface $output): int {
        $fileId = (int) $input->getArgument('fileId');
        $key = $input->getArgument('key');
        $value = $input->getArgument('value');
        $type = $input->getOption('type');

        $metadata = $this->filesMetadataManager->getMetadata($fileId, true);

        // storageId must be set before save
        // Get it from the file node
        // $node = ... resolve from fileId
        // $metadata->setStorageId($node->getStorage()->getCache()->getNumericStorageId());

        match ($type) {
            'int' => $metadata->setInt($key, (int) $value),
            'float' => $metadata->setFloat($key, (float) $value),
            'bool' => $metadata->setBool($key, (bool) $value),
            default => $metadata->setString($key, $value),
        };

        $this->filesMetadataManager->saveMetadata($metadata);

        $output->writeln(sprintf('Set %s=%s on file %d', $key, $value, $fileId));
        return 0;
    }
}
```

Register in `core/register_command.php`:

```php
use OC\Core\Command\FilesMetadata\Set;
// ...
$application->add(Server::get(Set::class));
```

### Usage

```bash
# After uploading both files and running occ files:scan:
occ metadata:set 42 files-live-photo 43
occ metadata:set 43 files-live-photo 42
```

### Batch script for live photos

```bash
#!/bin/bash
# Wire up live photo pairs from the JSON export
# Usage: ./nc-link-live-photos.sh live_photos.json user_password

NC_URL="https://your-nextcloud"
USER="username"
PASS="$2"
JSON_FILE="$1"

# For each pair, upload, get IDs, cross-link
jq -c '.live_photos[]' "$JSON_FILE" | while read pair; do
    still=$(echo "$pair" | jq -r '.still')
    video=$(echo "$pair" | jq -r '.video')

    still_name=$(basename "$still")
    video_name=$(basename "$video")

    # Upload
    curl -s -u "$USER:$PASS" -T "$still" "$NC_URL/remote.php/dav/files/$USER/Photos/$still_name"
    curl -s -u "$USER:$PASS" -T "$video" "$NC_URL/remote.php/dav/files/$USER/Photos/$video_name"

    # Get file IDs via PROPFIND
    still_id=$(curl -s -u "$USER:$PASS" -X PROPFIND \
        "$NC_URL/remote.php/dav/files/$USER/Photos/$still_name" \
        -H "Content-Type: application/xml" \
        -d '<?xml version="1.0"?><d:propfind xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns"><d:prop><oc:fileid/></d:prop></d:propfind>' \
        | grep -oP '<oc:fileid>\K\d+')

    video_id=$(curl -s -u "$USER:$PASS" -X PROPFIND \
        "$NC_URL/remote.php/dav/files/$USER/Photos/$video_name" \
        -H "Content-Type: application/xml" \
        -d '<?xml version="1.0"?><d:propfind xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns"><d:prop><oc:fileid/></d:prop></d:propfind>' \
        | grep -oP '<oc:fileid>\K\d+')

    # Cross-link
    curl -s -u "$USER:$PASS" -X PROPPATCH \
        "$NC_URL/remote.php/dav/files/$USER/Photos/$still_name" \
        -H "Content-Type: application/xml" \
        -d "<?xml version=\"1.0\"?><d:propertyupdate xmlns:d=\"DAV:\" xmlns:nc=\"http://nextcloud.org/ns\"><d:set><d:prop><nc:metadata-files-live-photo>$video_id</nc:metadata-files-live-photo></d:prop></d:set></d:propertyupdate>"

    curl -s -u "$USER:$PASS" -X PROPPATCH \
        "$NC_URL/remote.php/dav/files/$USER/Photos/$video_name" \
        -H "Content-Type: application/xml" \
        -d "<?xml version=\"1.0\"?><d:propertyupdate xmlns:d=\"DAV:\" xmlns:nc=\"http://nextcloud.org/ns\"><d:set><d:prop><nc:metadata-files-live-photo>$still_id</nc:metadata-files-live-photo></d:prop></d:set></d:propertyupdate>"

    echo "Linked: $still_name <-> $video_name (IDs: $still_id <-> $video_id)"
done
```

---

## Option C: Server-Side Auto-Detection (Metadata Listener)

For fully automatic detection — files dropped into Nextcloud outside of the official
clients — implement a metadata event listener that detects live photo pairs during
`occ files:scan --generate-metadata`.

### Approach

Register a listener for `MetadataLiveEvent` / `MetadataBackgroundEvent` that:

1. Receives the node being scanned
2. Checks the directory for a peer file (same base name, known live photo extensions)
3. If found, sets `files-live-photo` metadata on both files

### Listener skeleton

```php
<?php
declare(strict_types=1);

namespace OCA\LivePhotoDetect\Listener;

use OCP\EventDispatcher\Event;
use OCP\EventDispatcher\IEventListener;
use OCP\Files\File;
use OCP\Files\Folder;
use OCP\FilesMetadata\Event\MetadataBackgroundEvent;
use OCP\FilesMetadata\Event\MetadataLiveEvent;
use OCP\FilesMetadata\IFilesMetadataManager;

class LivePhotoMetadataListener implements IEventListener {
    // Known live photo pairs: still extension => video extension(s)
    private const LIVE_PHOTO_PAIRS = [
        'heic' => ['mov', 'mp4'],
        'heif' => ['mov', 'mp4'],
        'jpg'  => ['mov'],
        'jpeg' => ['mov'],
    ];

    public function __construct(
        private IFilesMetadataManager $metadataManager,
    ) {}

    public function handle(Event $event): void {
        if (!$event instanceof MetadataLiveEvent && !$event instanceof MetadataBackgroundEvent) {
            return;
        }

        $node = $event->getNode();
        if (!$node instanceof File) {
            return;
        }

        $ext = strtolower($node->getExtension());
        $parent = $node->getParent();

        // Check if this file could be part of a live photo pair
        $peerExts = null;
        if (isset(self::LIVE_PHOTO_PAIRS[$ext])) {
            $peerExts = self::LIVE_PHOTO_PAIRS[$ext];  // This is the still — look for video
        } else {
            // This might be the video — look for a still
            foreach (self::LIVE_PHOTO_PAIRS as $stillExt => $videoExts) {
                if (in_array($ext, $videoExts)) {
                    $peerExts = [$stillExt];
                    break;
                }
            }
        }

        if ($peerExts === null) return;

        $baseName = $node->getNameWithoutExtension();

        // Look for the peer in the same directory
        foreach ($peerExts as $peerExt) {
            $peerName = $baseName . '.' . $peerExt;
            if ($parent->nodeExists($peerName)) {
                $peerNode = $parent->get($peerName);
                if ($peerNode instanceof File) {
                    $this->linkLivePhotoPair($node, $peerNode);
                    return;
                }
            }
        }
    }

    private function linkLivePhotoPair(File $a, File $b): void {
        // Protect against O(N²) — if already linked, skip
        $metaA = $this->metadataManager->getMetadata($a->getId(), true);
        if ($metaA->getString('files-live-photo') !== '') return;

        $metaA->setStorageId($a->getStorage()->getCache()->getNumericStorageId());
        $metaA->setString('files-live-photo', (string) $b->getId());
        $this->metadataManager->saveMetadata($metaA);

        $metaB = $this->metadataManager->getMetadata($b->getId(), true);
        $metaB->setStorageId($b->getStorage()->getCache()->getNumericStorageId());
        $metaB->setString('files-live-photo', (string) $a->getId());
        $this->metadataManager->saveMetadata($metaB);
    }
}
```

Register in `lib/AppInfo/Application.php`:

```php
$context->registerEventListener(
    MetadataLiveEvent::class,
    LivePhotoMetadataListener::class
);
$context->registerEventListener(
    MetadataBackgroundEvent::class,
    LivePhotoMetadataListener::class
);
```

Then run:

```bash
occ files:scan --generate-metadata
```

---

## Comparison

| Approach | Effort | Requires HTTP | Works for existing files | Auto-detects |
|---|---|---|---|---|
| **A: WebDAV PROPPATCH** | Scripting only | Yes | Yes (need file IDs) | No — you supply the pairs |
| **B: Custom `occ` command** | Write PHP command | No | Yes (CLI-based) | No — you supply the pairs |
| **C: Metadata listener** | Write listener app | No | Yes (via `occ files:scan --generate-metadata`) | Yes — server-side detection |

**Recommendation:** Start with **Option A** (WebDAV) since `gphotos-takeout-tool`
already produces the pair list via `--live-photo-json`. It's the fastest path and
requires no Nextcloud code changes. If you're running `occ files:scan` on files
uploaded outside of Nextcloud clients regularly, add **Option C** as a
longer-term solution.
