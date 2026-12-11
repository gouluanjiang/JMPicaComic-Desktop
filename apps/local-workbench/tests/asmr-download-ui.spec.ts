import { expect, test } from "@playwright/test";
import { calls, installAsmr, openAsmr } from "./asmr-fixture.ts";

test("ticking files of a work queues them after the ASMR folder is chosen", async ({
  page,
}) => {
  const errors = await installAsmr(page);
  await openAsmr(page);
  await page
    .getByTestId("asmr-works")
    .getByRole("button", { name: "查看 合成音声作品 3", exact: true })
    .click();
  const detail = page.getByTestId("asmr-detail");
  await expect(detail).toContainText("合成音声作品 3");
  await detail.getByTestId("asmr-download-pick").click();
  const picker = page.getByTestId("asmr-download-picker");
  // Recommended: one of the two equal versions with its subtitle, the
  // bonus and the video; the other version and a file without an address
  // stay unticked.
  // A folder's own items, not those of the folders around it.
  const box = (folder: string, name: string) =>
    page
      .getByLabel(`选择文件夹 ${folder}`, { exact: true })
      .locator("xpath=ancestor::li[1]")
      .getByRole("checkbox", { name, exact: true });
  await expect(
    page.getByLabel("选择文件夹 SEあり", { exact: true }),
  ).toBeVisible();
  await picker.getByRole("button", { name: /SEあり/ }).click();
  await picker.getByRole("button", { name: /SEなし/ }).click();
  await expect(box("SEあり", "01.wav")).toBeChecked();
  await expect(box("SEあり", "01.wav.vtt")).toBeChecked();
  await expect(box("SEなし", "01.wav")).not.toBeChecked();
  await expect(box("SEなし", "01.wav.vtt")).not.toBeChecked();
  await expect(picker.getByRole("checkbox", { name: "PV.mp4" })).toBeChecked();
  await expect(
    picker.getByRole("checkbox", { name: "missing.wav" }),
  ).toBeDisabled();
  await expect(picker).toContainText("已选 5 个文件");
  // A folder box ticks everything below it.
  await page.getByLabel("选择文件夹 特典", { exact: true }).uncheck();
  await expect(picker).toContainText("已选 4 个文件");
  await page.getByLabel("选择文件夹 特典", { exact: true }).check();

  await picker.getByTestId("asmr-download-start").click();
  // The first download asks where ASMR files go.
  const root = page.getByTestId("asmr-download-root");
  await expect(root).toContainText("D:\\合成\\ASMR下载");
  await root.getByRole("button", { name: "使用这个文件夹" }).click();
  await expect(detail).toContainText("已加入 ASMR 下载队列");
  await expect(
    detail.getByRole("button", { name: "查看下载队列" }),
  ).toBeVisible();
  const started = await calls(page, "asmr_download_start");
  expect(started).toHaveLength(2);
  expect((started[1].args.fileIds as number[]).sort((a, b) => a - b)).toEqual([
    11, 12, 13, 31, 41,
  ]);
  expect(started[1].args.workId).toBe(1_000_003);

  // Opening the picker again shows the files already queued.
  await detail.getByTestId("asmr-download-pick").click();
  await expect(picker.getByRole("checkbox", { name: "PV.mp4" })).toBeDisabled();
  await expect(picker).toContainText("在队列中");
  await picker.getByRole("button", { name: "取消" }).click();

  // Cancelling clears the notice; the sidebar still leads to the queue.
  await expect(detail).not.toContainText("已加入 ASMR 下载队列");
  await page.getByTestId("nav-asmr-downloads").click();
  const queue = page.getByTestId("asmr-download-queue");
  await expect(queue).toContainText("D:\\合成\\ASMR下载");
  const task = queue.getByTestId("asmr-download-task");
  await expect(task).toContainText("RJ01000003");
  await expect(task).toContainText("下载中");
  await expect(task).toContainText("1/5 个文件");
  await task.getByRole("button", { name: "暂停" }).click();
  await expect(task).toContainText("已暂停");
  page.once("dialog", (dialog) => dialog.accept());
  await task.getByRole("button", { name: "放弃" }).click();
  await expect(task).toContainText("已放弃");
  await task.getByRole("button", { name: "清理" }).click();
  await expect(queue.getByTestId("asmr-download-task")).toHaveCount(0);
  expect(
    (await calls(page, "asmr_download_control")).map(
      (call) => call.args.action,
    ),
  ).toEqual(["pause", "abandon", "cleanup"]);
  // Only ids cross to the native side.
  for (const call of await calls(page)) {
    const text = JSON.stringify(call.args);
    expect(text).not.toContain("http");
    expect(text).not.toContain(":\\\\");
  }
  expect(
    await page.evaluate(() => window.workflowTest.unexpectedCommands),
  ).toEqual([]);
  expect(errors).toEqual([]);
});

test("the sidebar opens the ASMR queue and settings can change the folder", async ({
  page,
}) => {
  const errors = await installAsmr(page);
  await openAsmr(page);
  await page.getByTestId("nav-asmr-downloads").click();
  const queue = page.getByTestId("asmr-download-queue");
  await expect(queue).toContainText("还没有选择 ASMR 下载文件夹");
  await expect(queue).toContainText("还没有 ASMR 下载");
  await queue.getByRole("button", { name: "选择文件夹" }).click();
  await expect(queue).toContainText("E:\\合成选择");
  expect(errors).toEqual([]);
});
