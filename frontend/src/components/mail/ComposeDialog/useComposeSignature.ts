"use client";

import { useCallback, useEffect } from "react";
import {
  useComposeStore,
  replaceSignatureInBody,
  removeSignatureFromBody,
  injectSignature,
} from "@/stores/useComposeStore";
import { useIdentities } from "@/hooks/useIdentities";
import { plainToHtml, stripHtml } from "./utils";

/**
 * The From identity and its signature: picked when compose opens, swapped
 * with the identity, on and off with the signature button, and carried along
 * when the message switches between rich and plain text.
 */
export function useComposeSignature() {
  const {
    isOpen,
    body,
    fromIdentityId,
    isHtml,
    signatureHtml,
    signatureEnabled,
    setField,
    setFromIdentityId,
    setIsHtml,
    setSignatureHtml,
    setSignatureEnabled,
  } = useComposeStore();
  const { data: identities } = useIdentities();

  // Auto-select the default identity when dialog opens and no identity is set,
  // and inject signature into body
  useEffect(() => {
    if (isOpen && fromIdentityId === null && identities && identities.length > 0) {
      // A reopened draft keeps the identity it was written from (its From).
      const draftFrom = useComposeStore.getState().draftFrom?.toLowerCase();
      const defaultIdentity =
        (draftFrom ? identities.find((i) => i.email.toLowerCase() === draftFrom) : undefined) ??
        identities.find((i) => i.is_default) ??
        identities[0];
      setFromIdentityId(defaultIdentity.id);
      // Inject signature from the default identity, unless the body is a saved
      // draft's: the signature went into it when it was written (and was saved
      // with it), so adding it again showed it twice.
      if (defaultIdentity.signature_html && signatureEnabled) {
        setSignatureHtml(defaultIdentity.signature_html);
        if (!useComposeStore.getState().bodyHasSignature) {
          setField("body", injectSignature(body, defaultIdentity.signature_html, isHtml));
        }
      }
    }
  }, [isOpen, fromIdentityId, identities, setFromIdentityId]); // eslint-disable-line react-hooks/exhaustive-deps

  // A reply opens with the identity it is answered from (the address the mail
  // came to), so the effect above does not run: that identity's signature goes in once.
  const replySignaturePending = useComposeStore((s) => s.replySignaturePending);
  useEffect(() => {
    if (!isOpen || !replySignaturePending || fromIdentityId === null || !identities) return;
    useComposeStore.setState({ replySignaturePending: false });
    const identity = identities.find((i) => i.id === fromIdentityId);
    if (identity?.signature_html && signatureEnabled) {
      setSignatureHtml(identity.signature_html);
      setField("body", injectSignature(body, identity.signature_html, isHtml));
    }
  }, [isOpen, replySignaturePending, fromIdentityId, identities]); // eslint-disable-line react-hooks/exhaustive-deps

  /** Another From identity: its signature replaces the one in the text. */
  const changeIdentity = (newId: number | null) => {
    setFromIdentityId(newId);
    // Swap signature when identity changes
    if (identities && signatureEnabled) {
      const newIdentity = identities.find((i) => i.id === newId);
      const newSig = newIdentity?.signature_html || "";
      setSignatureHtml(newSig);
      setField("body", replaceSignatureInBody(body, newSig, isHtml));
    }
  };

  const toggleSignature = () => {
    const newEnabled = !signatureEnabled;
    setSignatureEnabled(newEnabled);
    if (newEnabled) {
      // Re-inject signature
      if (signatureHtml) {
        setField("body", injectSignature(removeSignatureFromBody(body, isHtml), signatureHtml, isHtml));
      }
    } else {
      // Remove signature from body
      setField("body", removeSignatureFromBody(body, isHtml));
    }
  };

  const toggleHtml = useCallback(() => {
    // The signature goes along as a signature (a block in HTML, "-- " text in
    // plain text), so switching identity or the signature button still find it.
    const withoutSignature = removeSignatureFromBody(body, isHtml);
    const signature = signatureEnabled && signatureHtml && withoutSignature !== body ? signatureHtml : "";
    if (isHtml) {
      // HTML → plain text: strip tags
      const text = stripHtml(signature ? withoutSignature : body);
      setField("body", signature ? injectSignature(text, signature, false) : text);
    } else {
      // Plain text → HTML: wrap lines in <p> tags
      const html = plainToHtml(signature ? withoutSignature : body);
      setField("body", signature ? injectSignature(html, signature) : html);
    }
    setIsHtml(!isHtml);
  }, [isHtml, body, setField, setIsHtml, signatureEnabled, signatureHtml]);

  return { identities, changeIdentity, toggleSignature, toggleHtml };
}
