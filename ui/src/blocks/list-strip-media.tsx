import { useCallback, useEffect, useState } from "react";
import type { ListItem } from "../contract/contract";
import { Badge } from "../components/badge";
import { DataIcon } from "../components/data-icons";
import { isMedia, MediaThumbnail } from "../components/media-thumbnail";
import { ICON_NAMES } from "../contract/limits";
import { Badges } from "./data-view-common";

export function StripMedia({ item, small, circle }: { item: ListItem; small: boolean; circle: boolean }) {
  const [failed, setFailed] = useState(false);
  const failure = useCallback(() => setFailed(true), []);
  useEffect(() => setFailed(false), [item.image]);
  const chip = item.shape === "chip" || !isMedia(item.image) || failed;
  const icon = item.icon && (ICON_NAMES as readonly string[]).includes(item.icon) ? item.icon : item.link ? "link" : "file";
  if (chip) return <span className="ks-list-strip-chip"><DataIcon name={icon} size="inline" /><span>{item.title}</span>{item.link && <span className="ks-list-external-icon"><DataIcon name="external-link" size="inline" /></span>}</span>;
  return <>
    <span className={`ks-list-strip-image${small && !isMedia(item.preview) ? " is-wide" : ""}`}>
      <MediaThumbnail media={item.image!} className={circle ? "is-circle" : ""} onFailure={failure} />
      {item.image_icon && <span className="ks-list-image-icon"><DataIcon name={item.image_icon} size="inline" /></span>}
      {item.image_badge && <span className="ks-list-image-badge"><Badge value={item.image_badge} /></span>}
    </span>
    {!small && <span className="ks-list-content"><span className="ks-list-title">{item.title}</span>{item.subtitle && <span className="ks-view-meta">{item.subtitle}</span>}</span>}
    {!small && item.meta && <span className="ks-view-meta">{item.meta}</span>}
    {!small && <Badges values={item.badges} />}
  </>;
}
